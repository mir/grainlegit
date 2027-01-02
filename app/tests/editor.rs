//! Runs the editor offscreen on the Mac's GPU, with synthetic touches.
#![cfg(target_os = "macos")]

use grainlegit_app::controls::{Panel, Section};
use grainlegit_app::edit::{Edit, Tool};
use grainlegit_app::engine::{Engine, Grain, SWATCHES, THUMBNAILS};
use grainlegit_app::export::{Format, Job};
use grainlegit_app::gallery::{Access, PICTURE_EDGE, Shot};
use grainlegit_app::geometry::Geometry;
use grainlegit_app::haptics::Haptic;
use grainlegit_app::import::Status;
use grainlegit_app::looks::LOOKS;
use grainlegit_app::photo::{self, Memory, Photo, Source};
use grainlegit_app::scene::{Paint, Rect, Scene};
use grainlegit_app::state::{Mode, Sheet};
use grainlegit_app::ui::{Notice, Page, Request, Touch, Ui};
use grainlegit_renderer::{FILTERS, Gain, PAPERS, jpeg::CANCELLED, negative_stocks};
use std::sync::Arc;

const SIZE: [u32; 2] = [1080, 2160];
const DENSITY: f32 = 3.0;

/// Grey patches above hard vertical stripes, which show how the glass bends what is behind it.
fn chart([width, height]: [u32; 2]) -> Memory {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = if y < height / 2 {
                [(40 + x * 5 / width * 40) as u8; 3]
            } else if x * 18 / width % 2 == 0 {
                [200, 90, 60]
            } else {
                [40, 90, 140]
            };
            rgba.extend([r, g, b, 255]);
        }
    }
    Memory {
        size: [width, height],
        rgba,
    }
}

fn natural() -> Edit {
    let natural = LOOKS.iter().position(|look| look.name == "Natural");
    Edit::plain().with_look(natural.unwrap())
}

/// The edit of a photo with a film and a print, which new photos don't have. It has no border.
fn printed() -> Edit {
    natural().with(Tool::Border, 0.0).with(Tool::Tears, 1.0)
}

/// GRAINLEGIT_PHOTO names a PPM file to use instead, for screenshots.
fn pictured() -> Memory {
    let Some(path) = std::env::var_os("GRAINLEGIT_PHOTO") else {
        return chart(SIZE);
    };
    let bytes = std::fs::read(path).unwrap();
    let header = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n');
    let start = header.map(|(index, _)| index).nth(2).unwrap() + 1;
    let text = std::str::from_utf8(&bytes[..start]).unwrap();
    let mut numbers = text.split_whitespace().skip(1).map(|n| n.parse().unwrap());
    Memory {
        size: [numbers.next().unwrap(), numbers.next().unwrap()],
        rgba: bytes[start..]
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
    }
}

struct Editor {
    source: Arc<dyn Source>,
    time: f64,
    ui: Ui,
    engine: Engine,
    screen: wgpu::Texture,
}

impl Editor {
    fn new(photo: impl Source + 'static) -> Self {
        Self::seeded(photo, 1)
    }

    fn seeded(photo: impl Source + 'static, seed: u64) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let mut engine = Engine::new(&adapter, format, None).unwrap();
        let mut ui = Ui::default();
        ui.resize(SIZE, DENSITY, [90.0, 40.0]);
        let source: Arc<dyn Source> = Arc::new(photo);
        engine
            .open(&Photo::load(source.clone(), seed).unwrap())
            .unwrap();
        ui.open(source.size());
        let screen = engine.device().create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            source,
            time: 0.0,
            ui,
            engine,
            screen,
        }
    }

    /// Pinches a place almost to full size, which is near enough.
    fn full_size(&mut self, [x, y]: [f32; 2]) {
        let apart = 50.0 * 0.97 / self.ui.scene().view.scale;
        self.touch(Touch::Down, 1, [x, y - 50.0]);
        self.touch(Touch::Down, 2, [x, y + 50.0]);
        self.touch(Touch::Move, 1, [x, y - apart]);
        self.touch(Touch::Move, 2, [x, y + apart]);
        self.touch(Touch::Up, 1, [x, y - apart]);
        self.touch(Touch::Up, 2, [x, y + apart]);
    }

    fn frame(&mut self, live: bool) -> Grain {
        let scene = self.ui.scene();
        let grain = self.engine.develop(&scene, live).unwrap();
        self.engine
            .paint(&scene, &self.screen.create_view(&Default::default()));
        grain
    }

    /// Lets animations and slow work finish, and returns the scene.
    fn settle(&mut self) -> Scene {
        for _ in 0..200 {
            self.time += 0.016;
            self.ui.tick(self.time);
        }
        assert!(!self.ui.animating());
        for request in self.ui.take_requests() {
            if let Request::Sample(geometry, at) = request {
                let sample = photo::sample(self.source.as_ref(), &geometry, at, &|read| {
                    self.engine.read(&read)
                });
                self.ui.set_sample(at, sample);
            }
        }
        let scene = self.ui.scene();
        self.engine.develop(&scene, false).unwrap();
        if let Some(key) = self.engine.missing_detail(&scene) {
            let detail = photo::load_detail(self.source.as_ref(), key).unwrap();
            self.engine.set_detail(&detail).unwrap();
            assert_eq!(self.engine.missing_detail(&scene), None);
        }
        while self.engine.thumbnail(&scene).unwrap() {}
        assert_eq!(self.frame(false), Grain::Exact);
        scene
    }

    fn touch(&mut self, touch: Touch, finger: i32, at: [f32; 2]) {
        self.time += 0.008;
        self.ui.touch(touch, finger, at, self.time);
        self.ui.scene();
    }

    fn tap(&mut self, at: [f32; 2]) {
        self.touch(Touch::Down, 1, at);
        self.touch(Touch::Up, 1, at);
    }

    fn drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        self.touch(Touch::Down, 1, from);
        for step in 1..=20 {
            let share = step as f32 / 20.0;
            self.touch(
                Touch::Move,
                1,
                [0, 1].map(|i| from[i] + (to[i] - from[i]) * share),
            );
        }
        // A pause, so that nothing keeps scrolling.
        self.time += 0.1;
        self.touch(Touch::Up, 1, to);
    }

    /// The middle of a text on the screen, if it shows.
    fn find(&mut self, wanted: &str) -> Option<[f32; 2]> {
        let scene = self.ui.scene();
        let page = scene.page.iter().flatten();
        page.chain(&scene.items)
            .rev()
            .find_map(|item| match &item.paint {
                Paint::Text { text, size, .. } if text == wanted => {
                    let at = [item.rect.x + size / 2.0, item.rect.y - size / 3.0];
                    // Not half hidden at the end of a row.
                    let screen = Rect::new(50.0, 0.0, SIZE[0] as f32 - 100.0, SIZE[1] as f32);
                    screen.contains(at).then_some(at)
                }
                _ => None,
            })
    }

    /// Taps a control by its text, scrolling its row to it if needed.
    fn press(&mut self, text: &str) {
        for _ in 0..12 {
            if let Some(at) = self.find(text) {
                self.tap(at);
                self.settle();
                return;
            }
            let row = self.panel().bottom() - 24.0 * DENSITY;
            self.drag([900.0, row], [500.0, row]);
            self.settle();
        }
        panic!("no {text:?} on the screen");
    }

    /// Scrolls the chips back to the first one.
    fn rewind(&mut self) {
        let row = self.panel().bottom() - 24.0 * DENSITY;
        for _ in 0..6 {
            self.drag([300.0, row], [900.0, row]);
            self.settle();
        }
    }

    /// Whether there is such a control, even if the row would have to scroll to it.
    fn offers(&mut self, wanted: &str) -> bool {
        let is = |paint: &Paint| matches!(paint, Paint::Text { text, .. } if text == wanted);
        self.ui.scene().items.iter().any(|item| is(&item.paint))
    }

    /// Whether such a control does something now.
    fn ready(&mut self, wanted: &str) -> bool {
        self.ui.scene().items.iter().any(|item| {
            matches!(&item.paint, Paint::Text { text, .. } if text == wanted)
                && item.color[3] == 1.0
        })
    }

    /// The glass around the slider and the chips.
    fn panel(&mut self) -> Rect {
        let scene = self.ui.scene();
        let glass = scene.items.iter().filter(|i| i.paint == Paint::Glass);
        glass
            .map(|item| item.rect)
            .find(|rect| rect.height > 70.0 * DENSITY)
            .expect("a panel")
    }

    /// A point on the slider.
    fn slider(&mut self, share: f32) -> [f32; 2] {
        let panel = self.panel();
        [
            panel.x + 16.0 * DENSITY + share * (panel.width - 32.0 * DENSITY),
            panel.y + 29.0 * DENSITY,
        ]
    }

    /// RGBA pixels of the screen, which GRAINLEGIT_SCREENS also saves as a PPM.
    fn screenshot(&self, name: &str) -> Vec<u8> {
        let [width, height] = SIZE;
        let stride = (width * 4).next_multiple_of(256);
        let device = self.engine.device();
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.screen.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            self.screen.size(),
        );
        self.engine.queue().submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        let rgba: Vec<u8> = mapped
            .chunks_exact(stride as usize)
            .flat_map(|row| &row[..width as usize * 4])
            .copied()
            .collect();
        if let Some(directory) = std::env::var_os("GRAINLEGIT_SCREENS") {
            let mut ppm = format!("P6 {width} {height} 255\n").into_bytes();
            ppm.extend(rgba.chunks_exact(4).flat_map(|p| &p[..3]));
            std::fs::write(std::path::Path::new(&directory).join(name), ppm).unwrap();
        }
        rgba
    }
}

/// Mean and standard deviation of green over a flat patch of the photo.
fn patch(rgba: &[u8]) -> (f64, f64) {
    let values: Vec<f64> = (400..600)
        .flat_map(|y| (480..600).map(move |x| (y * SIZE[0] as usize + x) * 4 + 1))
        .map(|index| rgba[index].into())
        .collect();
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
    (mean, variance.sqrt())
}

#[test]
fn a_slider_follows_the_finger_and_settles_on_an_exact_render() {
    let mut editor = Editor::new(chart(SIZE));
    editor.press("Film");
    editor.press("Grain");
    editor.press("Amount");
    editor.settle();
    let (_, grain) = patch(&editor.screenshot("grain-before.ppm"));
    let from = editor.slider(1.0 / 3.0);
    editor.touch(Touch::Down, 1, from);
    let mut live = 0;
    for step in 40..=100 {
        let at = editor.slider(step as f32 / 100.0);
        editor.touch(Touch::Move, 1, at);
        live += u32::from(editor.frame(true) == Grain::Live);
    }
    let to = editor.slider(1.0);
    editor.touch(Touch::Up, 1, to);
    assert!(live > 50, "only {live} live frames");
    assert_eq!(editor.ui.state.edit.get(Tool::Grain), 3.0);
    editor.settle();
    let (_, more) = patch(&editor.screenshot("grain-after.ppm"));
    println!("grain {grain:.2} -> {more:.2}");
    assert!(more > 1.3 * grain, "grain {grain} did not grow: {more}");
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit, Edit::default());
}

#[test]
fn taps_set_a_slider_and_double_taps_reset_it() {
    let mut editor = Editor::new(chart(SIZE));
    editor.press("Adjust");
    let at = editor.slider(0.75);
    editor.tap(at);
    editor.settle();
    assert_eq!(editor.ui.state.edit.get(Tool::Exposure), 1.5);
    editor.tap(at);
    editor.tap(at);
    editor.settle();
    assert_eq!(editor.ui.state.edit, Edit::default());
    // A reset is one step back.
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit.get(Tool::Exposure), 1.5);
}

#[test]
fn glass_blurs_the_photo_only_inside_the_panel() {
    let mut editor = Editor::new(chart(SIZE));
    // The photo reaches under the controls only when it is larger than the space above them.
    editor.touch(Touch::Down, 1, [500.0, 900.0]);
    editor.touch(Touch::Down, 2, [580.0, 900.0]);
    editor.touch(Touch::Move, 1, [460.0, 900.0]);
    editor.touch(Touch::Move, 2, [620.0, 900.0]);
    editor.touch(Touch::Up, 1, [460.0, 900.0]);
    editor.touch(Touch::Up, 2, [620.0, 900.0]);
    editor.drag([500.0, 900.0], [500.0, 700.0]);
    editor.settle();
    let panel = editor.panel();
    let rgba = editor.screenshot("glass.ppm");
    let jump = |y: f32| {
        let row = y as usize * SIZE[0] as usize;
        (400..680)
            .map(|x| rgba[(row + x) * 4].abs_diff(rgba[(row + x + 1) * 4]))
            .max()
            .unwrap()
    };
    let [open, behind] = [jump(panel.y - 30.0), jump(panel.y + 4.0 * DENSITY)];
    assert!(open > 60 && behind < 20, "open {open}, behind {behind}");
}

#[test]
fn pinch_keeps_the_photo_under_the_fingers() {
    let mut ui = Ui::default();
    ui.resize(SIZE, DENSITY, [0.0; 2]);
    ui.open([4320, 8640]);
    let source = |ui: &mut Ui, at: [f32; 2]| {
        let view = ui.scene().view;
        [0, 1].map(|axis| view.center[axis] + (at[axis] - SIZE[axis] as f32 / 2.0) / view.scale)
    };
    let fit = ui.scene().view.scale;
    let before = source(&mut ui, [540.0, 800.0]);
    ui.touch(Touch::Down, 1, [490.0, 800.0], 0.0);
    ui.touch(Touch::Down, 2, [590.0, 800.0], 0.0);
    for step in 1..=20 {
        let spread = 50.0 + 5.0 * step as f32;
        ui.touch(Touch::Move, 1, [540.0 - spread, 800.0], 0.1);
        ui.touch(Touch::Move, 2, [540.0 + spread, 800.0], 0.1);
    }
    let after = source(&mut ui, [540.0, 800.0]);
    let scale = ui.scene().view.scale;
    assert!(
        (scale / fit - 3.0).abs() < 0.05,
        "scaled by {}",
        scale / fit
    );
    for axis in 0..2 {
        assert!(
            (before[axis] - after[axis]).abs() * fit < 3.0,
            "{before:?} {after:?}"
        );
    }
    ui.touch(Touch::Move, 1, [535.0, 800.0], 0.2);
    ui.touch(Touch::Move, 2, [545.0, 800.0], 0.2);
    assert_eq!(ui.scene().view.scale, fit);
}

#[test]
fn a_small_photo_comes_closer_too() {
    let mut ui = Ui::default();
    ui.resize(SIZE, DENSITY, [0.0; 2]);
    ui.open([1200, 900]);
    ui.touch(Touch::Down, 1, [500.0, 800.0], 0.0);
    ui.touch(Touch::Down, 2, [580.0, 800.0], 0.0);
    ui.touch(Touch::Move, 1, [40.0, 800.0], 0.1);
    ui.touch(Touch::Move, 2, [1040.0, 800.0], 0.1);
    assert_eq!(ui.scene().view.scale, DENSITY);
}

#[test]
fn a_second_finger_turns_a_swipe_into_a_pinch() {
    let mut ui = Ui::default();
    ui.resize(SIZE, DENSITY, [0.0; 2]);
    ui.open([3000, 4000]);
    let fit = ui.scene().view.scale;
    ui.touch(Touch::Down, 1, [500.0, 800.0], 0.0);
    // Far enough to swipe.
    ui.touch(Touch::Move, 1, [440.0, 800.0], 0.02);
    ui.touch(Touch::Down, 2, [640.0, 800.0], 0.04);
    ui.touch(Touch::Move, 1, [340.0, 800.0], 0.06);
    ui.touch(Touch::Move, 2, [740.0, 800.0], 0.08);
    let scale = ui.scene().view.scale;
    assert!(
        (scale / fit - 2.0).abs() < 0.05,
        "scaled by {}",
        scale / fit
    );
    ui.touch(Touch::Up, 1, [340.0, 800.0], 0.1);
    ui.touch(Touch::Up, 2, [740.0, 800.0], 0.1);
    for frame in 0..120 {
        ui.tick(0.1 + f64::from(frame) / 60.0);
    }
    assert_eq!(ui.scene().view.scale, scale, "it stays there");
}

#[test]
fn full_size_shows_every_pixel_of_the_photo() {
    // Columns one pixel wide, which the smaller preview cannot hold.
    let size = [4000, 6000];
    let rgba = (0..size[0] * size[1])
        .flat_map(|i| {
            if i % size[0] % 2 == 0 {
                [220, 220, 220, 255]
            } else {
                [30, 30, 30, 255]
            }
        })
        .collect();
    let mut editor = Editor::new(Memory { size, rgba });
    let mut edit = printed();
    edit.set(Tool::Grain, 0.0);
    // On a smaller print, such fine lines blur in the paper.
    edit.set(Tool::PaperSize, 100.0);
    edit.set(Tool::Dust, 0.0);
    editor.ui.state.commit(edit);
    editor.full_size([540.0, 800.0]);
    assert_eq!(editor.settle().view.scale, 1.0);
    let rgba = editor.screenshot("full-size.ppm");
    let row = 800 * SIZE[0] as usize;
    for x in 300..700 {
        let [a, b] = [0, 1].map(|next| rgba[(row + x + next) * 4]);
        assert!(a.abs_diff(b) > 150, "{a} beside {b} at {x}");
    }
    // Closer, every line is wider, and still there.
    editor.touch(Touch::Down, 1, [440.0, 800.0]);
    editor.touch(Touch::Down, 2, [640.0, 800.0]);
    editor.touch(Touch::Move, 1, [0.0, 800.0]);
    editor.touch(Touch::Move, 2, [1079.0, 800.0]);
    editor.touch(Touch::Up, 1, [0.0, 800.0]);
    editor.touch(Touch::Up, 2, [1079.0, 800.0]);
    assert_eq!(editor.settle().view.scale, DENSITY);
    let rgba = editor.screenshot("closest.ppm");
    let step = DENSITY as usize;
    for x in 300..700 {
        let [a, b] = [0, step].map(|next| rgba[(row + x + next) * 4]);
        let [c, d] = [2 * step, 3 * step].map(|next| rgba[(row + x + next) * 4]);
        assert!(
            a.abs_diff(c) < 30 && b.abs_diff(d) < 30,
            "the same lines at {x}"
        );
    }
    for x in 300..700 {
        // Two lines of the photo.
        let pair = (x..x + 2 * step).map(|x| rgba[(row + x) * 4]);
        let (low, high) = (pair.clone().min().unwrap(), pair.max().unwrap());
        assert!(high - low > 100, "{low} to {high} at {x}");
    }
}

#[test]
fn crop_is_a_draft_until_applied() {
    let mut editor = Editor::new(pictured());
    editor.press("Adjust");
    editor.press("Crop");
    editor.settle();
    let whole = editor.engine_size();
    editor.press("Aspect ratio");
    editor.press("1:1");
    let to = editor.slider(0.6);
    let from = editor.slider(0.5);
    editor.drag(from, to);
    editor.settle();
    editor.screenshot("crop.ppm");
    let Some(Mode::Crop { geometry, .. }) = editor.ui.state.mode else {
        panic!("crop closed");
    };
    assert_eq!((geometry.ratio, geometry.straighten.round()), (2, 9.0));
    assert_eq!(editor.ui.state.edit.geometry, Geometry::default());
    editor.press("Apply");
    let scene = editor.settle();
    editor.screenshot("cropped.ppm");
    assert_eq!(scene.geometry, geometry);
    assert!(editor.engine_size() != whole);
    editor.ui.state.undo();
    editor.settle();
    assert_eq!(editor.engine_size(), whole);
}

/// The outline of the crop on the screen.
fn crop_outline(ui: &mut Ui) -> Rect {
    let scene = ui.scene();
    let ring = |paint: &Paint| matches!(paint, Paint::Ring(_));
    let item = scene.items.iter().find(|item| ring(&item.paint));
    item.expect("a crop").rect
}

/// The pixel of the photo at a point of the screen, while cropping.
fn cropped_pixel(ui: &mut Ui, at: [f32; 2]) -> [f32; 2] {
    let view = ui.scene().view;
    let [x, y] =
        [0, 1].map(|i| view.center[i] + (at[i] - view.viewport[i] as f32 / 2.0) / view.scale);
    let m = view.warp.expect("a crop");
    let w = m[6] * x + m[7] * y + m[8];
    [
        (m[0] * x + m[1] * y + m[2]) / w,
        (m[3] * x + m[4] * y + m[5]) / w,
    ]
}

fn crop_draft(ui: &Ui) -> Geometry {
    match ui.state.mode {
        Some(Mode::Crop { geometry, .. }) => geometry,
        _ => panic!("crop closed"),
    }
}

fn near(a: [f32; 2], b: [f32; 2], most: f32) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= most
}

#[test]
fn two_fingers_zoom_and_rotate_the_photo_under_the_crop() {
    let mut editor = Editor::new(pictured());
    editor.press("Adjust");
    editor.press("Crop");
    editor.settle();
    let window = crop_outline(&mut editor.ui);
    let middle = window.center();
    let fingers = |spread: f32, degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [-1.0, 1.0].map(|side| {
            [
                middle[0] + side * spread * cos,
                middle[1] + side * spread * sin,
            ]
        })
    };
    let [a, b] = fingers(120.0, 0.0);
    let held = cropped_pixel(&mut editor.ui, middle);
    editor.touch(Touch::Down, 1, a);
    editor.touch(Touch::Down, 2, b);
    // A small turn while zooming is an accident.
    for step in 1..=20 {
        let [a, b] = fingers(120.0 + 6.0 * step as f32, step as f32 * 0.15);
        editor.touch(Touch::Move, 1, a);
        editor.touch(Touch::Move, 2, b);
    }
    let zoomed = crop_draft(&editor.ui);
    assert_eq!(zoomed.straighten, 0.0);
    assert!((zoomed.size[0] - 0.5).abs() < 0.01, "{zoomed:?}");
    // A larger one is not.
    for step in 1..=20 {
        let [a, b] = fingers(240.0, 3.0 + step as f32);
        editor.touch(Touch::Move, 1, a);
        editor.touch(Touch::Move, 2, b);
        let now = crop_outline(&mut editor.ui);
        assert!(near([now.x, now.y], [window.x, window.y], 3.0), "{now:?}");
        assert!(near(now.center(), middle, 3.0), "{now:?}");
        let under = cropped_pixel(&mut editor.ui, middle);
        assert!(near(under, held, 3.0), "{under:?} {held:?}");
    }
    assert!((crop_draft(&editor.ui).straighten - 19.0).abs() < 0.6);
    // The finger that stays goes on from where it is.
    let before = crop_draft(&editor.ui);
    let [a, b] = fingers(240.0, 23.0);
    editor.touch(Touch::Up, 2, b);
    editor.touch(Touch::Move, 1, a);
    let after = crop_draft(&editor.ui);
    assert!(
        near(before.center, after.center, 0.002),
        "{before:?} {after:?}"
    );
    editor.touch(Touch::Up, 1, a);
    editor.settle();
    editor.screenshot("crop-pinched.ppm");
    let draft = crop_draft(&editor.ui);
    editor.press("Apply");
    let scene = editor.settle();
    editor.screenshot("crop-pinched-applied.ppm");
    assert_eq!(scene.geometry, draft);
}

#[test]
fn one_finger_moves_the_photo_under_the_crop() {
    let mut editor = Editor::new(chart(SIZE));
    editor.press("Adjust");
    editor.press("Crop");
    editor.settle();
    let window = crop_outline(&mut editor.ui);
    // A corner makes the crop smaller, and then the view closes in on it.
    let corner = [window.x, window.y];
    let to = [corner[0] + 300.0, corner[1] + 600.0];
    editor.touch(Touch::Down, 1, corner);
    editor.touch(Touch::Move, 1, to);
    let held = crop_outline(&mut editor.ui);
    assert!(near([held.x, held.y], to, 3.0), "{held:?} {to:?}");
    editor.touch(Touch::Up, 1, to);
    editor.settle();
    let closer = crop_outline(&mut editor.ui);
    assert!(closer.width > 1.1 * held.width, "{held:?} {closer:?}");
    let from = closer.center();
    let to = [from[0] + 90.0, from[1] + 120.0];
    let under = cropped_pixel(&mut editor.ui, from);
    editor.drag(from, to);
    let moved = cropped_pixel(&mut editor.ui, to);
    assert!(near(under, moved, 3.0), "{under:?} {moved:?}");
    let size = crop_draft(&editor.ui).size;
    // It stops at the edge, and turns back from there at once.
    editor.touch(Touch::Down, 1, from);
    for step in 1..=40 {
        editor.touch(Touch::Move, 1, [from[0] + 50.0 * step as f32, from[1]]);
    }
    let edge = crop_draft(&editor.ui);
    editor.touch(Touch::Move, 1, [from[0] + 1950.0, from[1]]);
    assert!(crop_draft(&editor.ui).center[0] > edge.center[0]);
    assert!(near(size, edge.size, 0.002), "{size:?} {edge:?}");
    editor.touch(Touch::Up, 1, [from[0] + 1950.0, from[1]]);
}

impl Editor {
    /// Size of the edited frame.
    fn engine_size(&mut self) -> [u32; 2] {
        let geometry = self.ui.scene().geometry;
        grainlegit_app::geometry::Layout::new(self.source.size(), &geometry).output
    }
}

#[test]
fn stocks_have_previews_and_change_the_photo() {
    let mut editor = Editor::new(pictured());
    editor.press("Film");
    editor.settle();
    let before = editor.screenshot("film.ppm");
    editor.press("Generic");
    editor.settle();
    assert_eq!(editor.ui.state.sheet, Some(Sheet::Stock));
    editor.screenshot("stocks.ppm");
    editor.press("Gold 200");
    editor.settle();
    assert_eq!(editor.ui.state.sheet, None);
    assert_eq!(editor.ui.state.edit.stock, 2);
    assert!(editor.screenshot("gold.ppm") != before);
}

#[test]
fn a_tap_on_a_look_makes_another_print() {
    let mut editor = Editor::new(pictured());
    let height = |editor: &mut Editor| {
        editor.settle();
        editor.panel().height
    };
    let clean = height(&mut editor);
    editor.press("Clean");
    assert!(
        !editor.ui.state.can_undo(),
        "Clean has nothing to make anew"
    );
    editor.press("Golden");
    assert!(height(&mut editor) > clean, "only Clean has no slider");
    let edit = editor.ui.state.edit.clone();
    let edit = edit.with(Tool::LookStrength, 1.3).with(Tool::Tears, 2.0);
    editor.ui.state.commit(edit.clone());
    let previews = editor.settle().thumbnails;
    let first = editor.screenshot("tap-first.ppm");
    editor.press("Golden");
    assert_eq!(editor.settle().thumbnails, previews);
    let second = editor.ui.state.edit.clone();
    assert!(editor.screenshot("tap-second.ppm") != first);
    let mut same = second.clone();
    same.mounted = edit.mounted;
    assert_eq!(same, edit, "only the print is another one");
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit, edit);
    // One that was undone does not come back.
    editor.press("Golden");
    let turns = [&edit, &second, &editor.ui.state.edit].map(|edit| edit.mounted.torn);
    assert!(turns[0] < turns[1] && turns[1] < turns[2], "{turns:?}");
}

/// Each part of a new print by itself, so that none is forgotten.
#[test]
fn another_print_changes_all_that_is_random() {
    let mut editor = Editor::new(chart([900, 1200]));
    for paper in 1..=PAPERS.len() {
        let mut edit = printed().with(Tool::Border, 10.0);
        edit.paper = paper;
        edit.set(Tool::ClothAge, 0.6);
        edit.mounted.folds = 1;
        edit.mounted.aging = 2;
        edit.set(Tool::Age, 0.6);
        let id = PAPERS[paper - 1].id;
        let (before, _) = export(&mut editor, &edit, "print");
        let print = edit.native().film.print;
        type Turn = fn(&mut grainlegit_app::edit::Mounted);
        let turns: [(&str, bool, Turn); 6] = [
            ("sheet", true, |mounted| mounted.sheet = 5),
            ("dust", true, |mounted| mounted.dusted = 5),
            ("marks", true, |mounted| mounted.handled = 5),
            ("tears", true, |mounted| mounted.torn = 5),
            ("folds", print.creases(), |mounted| mounted.folded = 5),
            ("years", !print.agings().is_empty(), |mounted| {
                mounted.aging_turn = 5;
            }),
        ];
        for (what, has, turn) in turns {
            let mut other = edit.clone();
            turn(&mut other.mounted);
            let (after, _) = export(&mut editor, &other, "print");
            assert!(!has || after != before, "{id}: {what}");
            let mut rolled = edit.mounted;
            rolled.roll(5);
            let mut all = rolled;
            turn(&mut all);
            assert_eq!(all, rolled, "a tap forgets the {what}");
        }
    }
}

/// The slider of a look begins at the photo, without a jump.
#[test]
fn a_look_grows_out_of_the_photo() {
    let mut editor = Editor::new(chart([1500, 2000]));
    for name in ["Vivid", "Golden", "Storm", "Gritty", "Antique", "Dream"] {
        let look = LOOKS.iter().position(|look| look.name == name).unwrap();
        let mut of = |strength: f32| {
            let edit = Edit::plain()
                .with_look(look)
                .with(Tool::LookStrength, strength);
            let (rgb, _) = export(&mut editor, &edit, &format!("grows-{name}-{strength}"));
            let [width, height] = edit.framed([1500, 2000]);
            // The picture, away from its sides.
            let mut picture = Vec::new();
            for y in 200..1800 {
                let at =
                    ((y + (height - 2000) / 2) * width + (width - 1500) / 2 + 200) as usize * 3;
                picture.extend_from_slice(&rgb[at..at + 1100 * 3]);
            }
            picture
        };
        let [none, little] = [of(0.0), of(0.02)];
        let apart = none
            .iter()
            .zip(&little)
            .map(|(a, b)| f64::from(a.abs_diff(*b)));
        let mean = apart.sum::<f64>() / none.len() as f64;
        assert!(mean < 3.0, "{name} jumps by {mean:.1}");
        println!("{name}: {mean:.2}");
    }
}

#[test]
fn a_look_is_one_step_and_its_print_can_be_changed() {
    let mut editor = Editor::new(pictured());
    let before = editor.settle();
    let previews = before.thumbnails.clone().expect("previews");
    assert_eq!(previews.edits.len(), LOOKS.len());
    let clean = editor.screenshot("looks.ppm");
    editor.press("Vivid");
    let after = editor.settle();
    // The same previews, so that none of them has to be rendered again.
    assert_eq!(after.thumbnails, Some(previews));
    assert!(editor.screenshot("vivid.ppm") != clean);
    let look = editor.ui.state.edit.look().unwrap();
    assert_eq!(LOOKS[look].name, "Vivid");

    let [from, to] = [0.6, 0.0].map(|share| editor.slider(share));
    editor.drag(from, to);
    let weak = editor.settle();
    assert_eq!(weak.thumbnails, after.thumbnails);
    let edit = &editor.ui.state.edit;
    assert_eq!(edit.look(), Some(look));
    assert_eq!(edit.get(Tool::Grain), 0.0);
    assert!(edit.native().film.bypass(), "as it came from the camera");
    editor.screenshot("look-weak.ppm");
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit.get(Tool::LookStrength), 1.0);

    editor.press("Print");
    editor.settle();
    let vivid = editor.screenshot("print.ppm");
    let [from, to] = [0.6, 1.0].map(|share| editor.slider(share));
    editor.drag(from, to);
    editor.settle();
    assert_eq!(editor.ui.state.edit.get(Tool::PaperStrength), 1.5);
    assert!(editor.screenshot("print-strong.ppm") != vivid);
    editor.press("Gloss");
    let sheet = editor.settle();
    assert_eq!(editor.ui.state.sheet, Some(Sheet::Paper));
    assert_eq!(sheet.thumbnails.unwrap().edits.len(), PAPERS.len() + 1);
    editor.screenshot("papers.ppm");
    editor.press("Matte");
    assert_eq!(editor.ui.state.edit.look(), None);
    for _ in 0..3 {
        editor.ui.state.undo();
    }
    assert_eq!(editor.ui.state.edit, Edit::default());
}

#[test]
fn previews_of_papers_have_a_close_up_of_the_sheet() {
    let mut editor = Editor::new(pictured());
    editor.press("Print");
    editor.settle();
    let paper = |id: &str| PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
    let mut seen = Vec::new();
    for id in ["cotton", "linen", "wool"] {
        editor.ui.state.edit.paper = paper(id);
        editor.settle();
        editor.press(PAPERS[paper(id) - 1].name);
        let scene = editor.settle();
        assert_eq!(editor.ui.state.sheet, Some(Sheet::Paper));
        let place = scene
            .items
            .iter()
            .find(|item| item.paint == Paint::Swatch(paper(id) as u32))
            .unwrap_or_else(|| panic!("{id} has no close-up in view"))
            .rect;
        let screen = editor.screenshot(&format!("paper-{id}.ppm"));
        let [x, y] = place.center().map(|v| v as usize);
        let half = place.width as usize / 3;
        let values: Vec<f64> = (y - half..y + half)
            .flat_map(|y| (x - half..x + half).map(move |x| (y * SIZE[0] as usize + x) * 4 + 1))
            .map(|at| f64::from(screen[at]))
            .collect();
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let contrast = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
        assert!((90.0..230.0).contains(&mean), "{id}: {mean}");
        assert!(contrast.sqrt() > 1.5, "{id}: {contrast}");
        assert!(!seen.contains(&values), "{id} looks like another");
        seen.push(values);
        editor.ui.state.sheet = None;
    }
}

#[test]
fn each_material_has_its_own_controls() {
    let mut editor = Editor::new(pictured());
    editor.press("Print");
    editor.press("Texture");
    let paper = |id: &str| PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
    for (id, own, other) in [
        ("cotton", "Neps", "Straw"),
        ("linen", "Straw", "Neps"),
        ("wool", "Curl", "Thread size"),
        ("cinema", "Pattern size", "Ripples"),
        ("gloss", "Surface", "Dye grain"),
        ("fibre", "Ripples", "Pattern size"),
        ("platinum", "Metal grain", "Ripples"),
    ] {
        editor.ui.state.select_paper(paper(id));
        editor.settle();
        editor.screenshot(&format!("making-{id}.ppm"));
        assert!(editor.offers(own), "{id} {own}");
        assert!(!editor.offers(other), "{id} {other}");
        assert!(!editor.offers("Grain"), "{id}");
        let cloth = ["cotton", "linen", "wool"].contains(&id);
        assert_eq!(editor.offers("Relief"), cloth, "{id}");
    }
}

#[test]
fn a_slider_of_the_sheet_shows_it_from_close_by() {
    let mut editor = Editor::new(pictured());
    let paper = |id: &str| PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
    for (id, tool, name) in [
        ("linen", Tool::ClothSlubs, "Slubs"),
        ("cotton", Tool::ClothBleed, "Ink bleed"),
        ("linen", Tool::ClothGaps, "Gaps"),
        ("wool", Tool::WoolCurl, "Curl"),
        ("cinema", Tool::PaperTexture, "Pattern depth"),
        ("matte", Tool::PlasticPattern, "Pattern size"),
        ("gloss", Tool::PaperGloss, "Surface"),
        ("fibre", Tool::BarytaRipples, "Ripples"),
        ("fibre", Tool::BarytaTooth, "Fine tooth"),
        ("fibre", Tool::PaperGrain, "Silver grain"),
        ("platinum", Tool::PaperPress, "Press"),
        ("platinum", Tool::RagFelt, "Felt size"),
        ("platinum", Tool::RagMarks, "Felt marks"),
        ("platinum", Tool::RagFibres, "Fibres"),
        ("platinum", Tool::PaperCoating, "Brushwork"),
        ("cinema", Tool::Border, "Width"),
        ("gloss", Tool::Dust, "Dust & scratches"),
        ("wool", Tool::Dust, "Dust"),
        ("platinum", Tool::Border, "Width"),
        ("linen", Tool::Border, "Width"),
        ("wool", Tool::Border, "Width"),
        ("fibre", Tool::Tears, "Big tears"),
        ("platinum", Tool::Tears, "Big tears"),
        ("cotton", Tool::Tears, "Big tears"),
        ("wool", Tool::Tears, "Big tears"),
        ("fibre", Tool::TearLength, "Tear depth"),
        ("cotton", Tool::TearLength, "Tear depth"),
        ("fibre", Tool::TearWidth, "Tear width"),
        ("cotton", Tool::TearWidth, "Tear width"),
        ("fibre", Tool::TornEdge, "Torn edge"),
        ("fibre", Tool::WearMarks, "Wear marks"),
        ("fibre", Tool::BentCorners, "Bent corners"),
        ("fibre", Tool::FoldThickness, "Fold thickness"),
        ("cinema", Tool::FoldWear, "Fold wear"),
        ("linen", Tool::FoldWear, "Fold wear"),
    ] {
        let mut edit = Edit::default();
        edit.paper = paper(id);
        let of_edge = matches!(
            tool,
            Tool::Tears
                | Tool::TearLength
                | Tool::TearWidth
                | Tool::TornEdge
                | Tool::WearMarks
                | Tool::BentCorners
        );
        if of_edge {
            edit.set(Tool::Border, 12.0);
        } else if tool.mounts() && tool != Tool::Border {
            edit.mounted.folds = if id == "linen" { 2 } else { 3 };
        }
        editor.ui.state.commit(edit);
        editor.ui.state.select_section(match tool {
            Tool::Border => Section::Border,
            Tool::FoldThickness | Tool::FoldWear => Section::Folds,
            _ if of_edge => Section::Folds,
            Tool::Dust => Section::Age,
            _ => Section::Texture,
        });
        editor.settle();
        editor.rewind();
        editor.press(name);
        assert_eq!(editor.ui.state.tool, tool);
        let ruler = editor.panel().y + 30.0 * DENSITY;
        editor.touch(Touch::Down, 1, [540.0, ruler]);
        let mut seen = Vec::new();
        for x in [160.0, 940.0] {
            for step in 1..=5 {
                let from = if x < 540.0 { 540.0 } else { 160.0 };
                let at = from + (x - from) * step as f32 / 5.0;
                editor.touch(Touch::Move, 1, [at, ruler]);
            }
            editor.frame(true);
            let scene = editor.ui.scene();
            assert!(scene.close_up.is_some(), "{id} {name}");
            let shown = scene.items.iter().find(|item| item.paint == Paint::CloseUp);
            let place = shown.expect("a close-up").rect;
            let side = if x < 540.0 { "low" } else { "high" };
            let screen = editor.screenshot(&format!("close-{id}-{tool:?}-{side}.ppm"));
            let [x, y] = place.center().map(|v| v as usize);
            let half = place.width as usize / 3;
            seen.push(
                (y - half..y + half)
                    .flat_map(|y| {
                        let start = (y * SIZE[0] as usize + x - half) * 4;
                        screen[start..start + 8 * half].to_vec()
                    })
                    .collect::<Vec<u8>>(),
            );
        }
        assert!(seen[0] != seen[1], "{id} {name}");
        editor.touch(Touch::Up, 1, [940.0, ruler]);
        assert!(editor.ui.scene().close_up.is_none());
        editor.settle();
    }
}

/// Moves sliders, and expects each to change its chart.
fn charts_change(section: Section, id: &str, tools: &[Tool]) {
    let mut editor = Editor::new(pictured());
    let paper = PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
    let mut dull = Vec::new();
    for &tool in tools {
        let mut edit = Edit::default().with_stock(1);
        edit.paper = paper;
        if tool == Tool::CoarseFraction {
            edit.stock_grain_mix = false;
        }
        editor.ui.state.commit(edit);
        editor.ui.state.select_section(section);
        editor.ui.state.tool = tool;
        assert_eq!(editor.ui.state.slider(), Some(tool));
        editor.settle();
        let ruler = editor.panel().y
            + if tool == Tool::CoarseFraction {
                68.0
            } else {
                30.0
            } * DENSITY;
        editor.touch(Touch::Down, 1, [540.0, ruler]);
        let mut seen = Vec::new();
        for (side, to) in [("low", 130.0), ("high", 950.0)] {
            for x in [500.0, 600.0, to] {
                editor.touch(Touch::Move, 1, [x, ruler]);
            }
            editor.frame(true);
            let scene = editor.ui.scene();
            let explained = scene.close_up.expect("a chart");
            assert!(explained.before.is_some(), "{tool:?}");
            let shown = scene.items.iter().find(|item| item.paint == Paint::CloseUp);
            let place = shown.expect("a chart").rect;
            let screen = editor.screenshot(&format!("chart-{tool:?}-{side}.ppm"));
            // The lower half, without the value on it.
            let [left, top] = [place.x + 20.0, place.y + 0.52 * place.height].map(|v| v as usize);
            let [width, height] = [place.width - 40.0, 0.28 * place.height].map(|v| v as usize);
            let pixels = (top..top + height).flat_map(|y| {
                let start = (y * SIZE[0] as usize + left) * 4;
                screen[start..start + 4 * width].to_vec()
            });
            seen.push(pixels.collect::<Vec<u8>>());
        }
        let apart: Vec<u8> = (seen[0].iter().zip(&seen[1]))
            .map(|(a, b)| a.abs_diff(*b))
            .collect();
        let mean = apart.iter().map(|&v| f64::from(v)).sum::<f64>() / apart.len() as f64;
        // A change may be small, but clear.
        let clear = apart.iter().filter(|&&apart| apart > 12).count();
        if mean < 0.7 && 200 * clear < apart.len() {
            dull.push((tool, mean, clear));
        }
        editor.touch(Touch::Up, 1, [950.0, ruler]);
        assert!(editor.ui.scene().close_up.is_none());
    }
    assert!(
        dull.is_empty(),
        "these hardly change their charts: {dull:?}"
    );
}

#[test]
fn the_strength_of_a_look_has_a_chart_that_other_edits_leave_alone() {
    let mut editor = Editor::new(pictured());
    let golden = LOOKS.iter().position(|look| look.name == "Golden").unwrap();
    editor.ui.state.commit(Edit::default().with_look(golden));
    let mut charts = Vec::new();
    for exposure in [0.0, 2.0] {
        let edit = editor.ui.state.edit.clone().with(Tool::Exposure, exposure);
        editor.ui.state.commit(edit);
        editor.ui.state.select_section(Section::Looks);
        editor.settle();
        let ruler = editor.panel().y + 23.0 * DENSITY;
        editor.touch(Touch::Down, 1, [500.0, ruler]);
        for x in [400.0, 300.0, 150.0] {
            editor.touch(Touch::Move, 1, [x, ruler]);
        }
        editor.frame(true);
        let chart = editor.ui.scene().close_up.expect("a chart");
        assert_ne!(chart.before.as_ref(), Some(&chart.now));
        charts.push(chart);
        editor.touch(Touch::Up, 1, [150.0, ruler]);
    }
    assert_eq!(charts[0], charts[1]);
}

#[test]
fn sliders_of_the_film_have_charts() {
    use Tool::*;
    charts_change(
        Section::Stock,
        "cinema",
        &[StockStrength, CameraExposure, Development],
    );
    charts_change(
        Section::Grain,
        "cinema",
        &[Grain, GrainSize, GrainStrength, GrainTone, GrainColour],
    );
}

#[test]
fn sliders_of_the_clouds_have_charts() {
    use Tool::*;
    charts_change(
        Section::Clouds,
        "cinema",
        &[
            GrainLoad,
            CoarseFraction,
            RedCloudSize,
            GreenCloudSize,
            BlueCloudSize,
        ],
    );
}

#[test]
fn sliders_of_the_lens_have_charts() {
    use Tool::*;
    charts_change(
        Section::Glass,
        "cinema",
        &[LensAperture, LensGlow, LensHaze],
    );
    charts_change(
        Section::Edges,
        "cinema",
        &[LensVignette, LensSoftness, LensWarmth, LensSaturation],
    );
}

#[test]
fn wrinkles_have_a_chart() {
    for id in ["cotton", "linen", "wool"] {
        charts_change(Section::Texture, id, &[Tool::ClothWrinkles]);
    }
}

#[test]
fn sliders_of_the_print_have_charts() {
    use Tool::*;
    charts_change(
        Section::Tones,
        "cinema",
        &[PaperContrast, PaperBrightness, PaperBlack, PaperTone],
    );
    charts_change(Section::Paper, "cinema", &[PaperStrength, PaperSize]);
    charts_change(Section::Tones, "platinum", &[PaperPalladium, PaperHumidity]);
}

#[test]
fn sliders_of_the_adjustments_have_charts() {
    use Tool::*;
    charts_change(
        Section::Light,
        "cinema",
        &[
            Exposure, Brightness, Highlights, Shadows, Contrast, Whites, Blacks, Sharpen,
        ],
    );
    charts_change(
        Section::Colour,
        "cinema",
        &[Vibrance, Temperature, Tint, Saturation],
    );
}

#[test]
fn papers_of_iron_have_the_controls_of_their_chemistry() {
    let mut editor = Editor::new(pictured());
    editor.press("Print");
    let paper = |id: &str| PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
    for (id, iron) in [
        ("cinema", false),
        ("fibre", false),
        ("cotton", false),
        ("platinum", true),
    ] {
        editor.ui.state.select_paper(paper(id));
        editor.settle();
        editor.screenshot(&format!("print-{id}.ppm"));
        for (section, control, offered) in [
            (Section::Tones, "Palladium", iron),
            (Section::Tones, "Humidity", iron),
            (Section::Tones, "Bleach bypass", false),
            (Section::Age, "Dust & scratches", !iron && id != "cotton"),
            (Section::Texture, "Press", iron),
        ] {
            editor.ui.state.select_section(section);
            assert_eq!(editor.offers(control), offered, "{id} {control}");
        }
    }
    // The last is platinum, which is brushed by hand.
    editor.press("Brushwork");
    assert_eq!(editor.ui.state.edit.native().film.print.paper_coating, 1.0);
}

#[test]
fn filters_are_offered_for_black_and_white_film() {
    let mut editor = Editor::new(pictured());
    editor.press("Film");
    editor.settle();
    assert!(editor.find("Filter").is_none());
    let classic = LOOKS.iter().position(|look| look.name == "Classic");
    let classic = editor.ui.state.edit.with_look(classic.unwrap());
    editor.ui.state.commit(classic);
    editor.press("Filter");
    editor.settle();
    editor.screenshot("filters.ppm");
    editor.press("Red");
    assert_eq!(FILTERS[editor.ui.state.edit.filter].id, "red");
    assert_eq!(editor.ui.state.sheet, None);
}

#[test]
fn photos_open_with_their_look_in_view() {
    let mut editor = Editor::new(chart(SIZE));
    assert_eq!(editor.ui.state.panel(), Panel::Looks);
    for name in ["Clean", "Golden", "Antique"] {
        let look = LOOKS.iter().position(|look| look.name == name).unwrap();
        editor.ui.edit(Edit::default().with_look(look), true);
        editor.ui.open(SIZE);
        editor.settle();
        assert_eq!(editor.ui.state.panel(), Panel::Looks);
        assert!(editor.find(name).is_some(), "{name} is out of view");
    }
}

#[test]
fn every_look_has_a_preview() {
    assert!(LOOKS.len().max(negative_stocks().len() + 1) <= THUMBNAILS as usize);
    // Swatches of the papers share the thumbnails' layers, after the previews of the papers.
    assert!(PAPERS.len() <= SWATCHES as usize);
    assert!(PAPERS.len() + 1 + SWATCHES as usize / 4 <= THUMBNAILS as usize);
}

#[test]
fn curves_change_the_photo_and_cancel_restores_it() {
    let mut editor = Editor::new(chart(SIZE));
    editor.settle();
    let (before, _) = patch(&editor.screenshot("curve-before.ppm"));
    editor.press("Adjust");
    editor.press("Curves");
    let panel = editor.panel();
    let middle = [panel.center()[0], panel.y + 80.0 * DENSITY];
    editor.drag(middle, [middle[0], middle[1] - 300.0]);
    editor.settle();
    let (raised, _) = patch(&editor.screenshot("curves.ppm"));
    assert!(raised > before + 15.0, "{before} -> {raised}");
    assert!(editor.ui.back());
    assert_eq!(editor.ui.state.edit, Edit::default());
}

#[test]
fn white_balance_makes_the_tapped_area_neutral() {
    let rgba = [200, 150, 110, 255].repeat(1000 * 1500);
    let mut editor = Editor::new(Memory {
        size: [1000, 1500],
        rgba,
    });
    // Neither a film nor a paper should tint it.
    editor.ui.state.commit(Edit::plain());
    editor.press("Adjust");
    editor.press("Colour");
    editor.press("WB picker");
    assert!(!editor.ui.state.can_apply());
    editor.tap([540.0, 700.0]);
    editor.settle();
    assert!(editor.ui.state.can_apply());
    editor.screenshot("balance.ppm");
    editor.press("Apply");
    let rgba = editor.screenshot("balanced.ppm");
    let mut mean = [0.0; 3];
    for y in 400..600 {
        for x in 450..630 {
            for (channel, mean) in mean.iter_mut().enumerate() {
                *mean += f64::from(rgba[(y * SIZE[0] as usize + x) * 4 + channel]) / 36000.0;
            }
        }
    }
    let spread = mean.iter().fold(0.0, |a: f64, b| a.max(*b))
        - mean.iter().fold(255.0, |a: f64, b| a.min(*b));
    assert!(spread < 6.0, "{mean:?}");
}

#[test]
fn every_panel_lays_out() {
    let mut editor = Editor::new(pictured());
    editor.press("Adjust");
    editor.screenshot("adjust.ppm");
    editor.press("Lens");
    editor.settle();
    assert_eq!(editor.ui.state.panel(), Panel::Lens);
    let to = editor.slider(0.0);
    let from = editor.slider(0.9);
    editor.drag(from, to);
    editor.settle();
    assert_eq!(editor.ui.state.edit.get(Tool::LensAperture), 1.4);
    editor.screenshot("lens.ppm");
    editor.press("Film");
    editor.press("Format");
    editor.settle();
    editor.screenshot("format.ppm");
    editor.press("Super 16");
    assert_eq!(editor.ui.state.edit.format, 0);
}

#[test]
fn the_menu_keeps_its_place_and_takes_changes_back() {
    let mut editor = Editor::new(pictured());
    // Clean has no sheet, and the Table tab offers one.
    editor.press("Table");
    assert!(editor.offers("Choose a material to make a print"));
    editor.screenshot("table-empty.ppm");
    editor.press("None");
    assert_eq!(editor.ui.state.sheet, Some(Sheet::Paper));
    editor.press("Gloss");
    assert_eq!(editor.ui.state.section, Section::Border);
    assert!(editor.offers("Width"));

    editor.ui.state.commit(natural());
    let look = natural();
    let mut height = None;
    for panel in Panel::ALL.into_iter().skip(1) {
        for &section in panel.sections() {
            editor.ui.state.select_section(section);
            editor.settle();
            editor.screenshot(&format!("menu-{section:?}.ppm"));
            // The photo stays where it is.
            let now = editor.panel().height;
            assert_eq!(*height.get_or_insert(now), now, "{section:?}");
            assert!(editor.ui.state.slider().is_some(), "{section:?}");
        }
    }

    // A tab opens where it was left.
    editor.press("Film");
    editor.press("Grain");
    editor.press("Lens");
    editor.press("Film");
    assert_eq!(editor.ui.state.section, Section::Grain);

    // Nothing was changed, so this only opens it again.
    editor.press("Grain");
    assert_eq!(editor.ui.state.edit, look);
    let to = editor.slider(1.0);
    editor.tap(to);
    for _ in 0..30 {
        editor.time += 0.016;
        editor.ui.tick(editor.time);
    }
    assert_ne!(editor.ui.state.edit, look);
    editor.settle();
    editor.screenshot("menu-changed.ppm");
    editor.press("Stock");
    editor.screenshot("menu-dot.ppm");
    // From another section, the first tap opens it, and the next one takes the change back.
    editor.press("Grain");
    assert_ne!(editor.ui.state.edit, look);
    editor.press("Grain");
    assert_eq!(editor.ui.state.edit, look);
    editor.ui.state.undo();
    assert_ne!(editor.ui.state.edit, look);
}

/// Exports an edit, and returns the pixels that went into the file, as RGB on the grey of the
/// editor, and the file.
fn export(editor: &mut Editor, edit: &Edit, name: &str) -> (Vec<u8>, Vec<u8>) {
    let path = std::env::temp_dir().join(format!("grainlegit-{name}-{}.photo", std::process::id()));
    let native = edit.native();
    let export = editor.engine.export(native, &edit.geometry).unwrap();
    let mut size = [0, 0];
    let mut parts = Vec::new();
    let progress = std::cell::Cell::new(0.0);
    let job = Job {
        source: editor.source.as_ref(),
        geometry: edit.geometry,
        edit: native,
        seed: 1,
        cancelled: &|| false,
        progress: &|share| {
            assert!(share > progress.get());
            progress.set(share);
        },
    };
    job.run(&path, &mut |inner, detail| {
        let tile = editor.engine.tile(&export, inner, &detail)?;
        size = [inner[2].max(size[0]), inner[3].max(size[1])];
        parts.push((inner, tile.clone()));
        Ok(tile)
    })
    .unwrap();
    let mut rgba = vec![0; size[0] as usize * size[1] as usize * 4];
    for ([left, top, right, _], tile) in parts {
        let bytes = (right - left) as usize * 4;
        for (row, pixels) in tile.chunks_exact(bytes).enumerate() {
            let at = ((top as usize + row) * size[0] as usize + left as usize) * 4;
            rgba[at..at + bytes].copy_from_slice(pixels);
        }
    }
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(!path.with_extension("rows").exists());
    let start: &[u8] = match Format::of(&native) {
        Format::Jpeg => &[0xff, 0xd8],
        Format::Png => b"\x89PNG",
    };
    assert!(file.starts_with(start));
    let shown = |p: &[u8]| {
        let alpha = f32::from(p[3]) / 255.0;
        [0, 1, 2].map(|i| (f32::from(p[i]) * alpha + 16.0 * (1.0 - alpha)).round() as u8)
    };
    (rgba.chunks_exact(4).flat_map(shown).collect(), file)
}

#[test]
fn an_export_matches_the_full_size_view() {
    let mut editor = Editor::new(chart([2400, 3200]));
    editor.press("Adjust");
    let mut edit = printed().with(Tool::Exposure, 0.4);
    edit.set(Tool::LensAperture, 1.4);
    edit.geometry.turns = 1;
    editor.ui.state.commit(edit.clone());
    editor.full_size([540.0, 800.0]);
    let view = editor.settle().view;
    assert_eq!(view.scale, 1.0);
    let screen = editor.screenshot("before-export.ppm");
    let (rgb, jpeg) = export(&mut editor, &edit, "view");
    assert_eq!(rgb.len(), 3200 * 2400 * 3);
    let [left, top] = [0, 1].map(|i| (view.center[i] - SIZE[i] as f32 / 2.0).round() as i32);
    let mut worst = 0;
    // Between the toolbar and the panel.
    for y in 400..1400 {
        for x in 0..SIZE[0] as i32 {
            for channel in 0..3 {
                let shown = screen[((y * SIZE[0] as i32 + x) * 4 + channel) as usize];
                let at = ((top + y) * 3200 + left + x) * 3 + channel;
                worst = worst.max(shown.abs_diff(rgb[at as usize]));
            }
        }
    }
    println!("export differs from the screen by at most {worst}");
    assert!(worst <= 2, "{worst}");
    let text = String::from_utf8_lossy(&jpeg);
    assert!(text.contains("grainlegit:Seed=\"1\" grainlegit:Edge=\"3200\""));
    if let Some(folder) = std::env::var_os("GRAINLEGIT_SCREENS") {
        std::fs::write(std::path::Path::new(&folder).join("export.jpg"), jpeg).unwrap();
    }
}

#[test]
fn a_border_and_folds_are_chosen_and_exported_as_they_look() {
    // With this seed, the part that is compared has a tear and a worn place.
    let mut editor = Editor::seeded(chart([2400, 3200]), 2);
    let mut edit = printed();
    edit.geometry.turns = 1;
    edit.paper = PAPERS.iter().position(|paper| paper.id == "linen").unwrap() + 1;
    editor.ui.state.commit(edit);
    editor.press("Table");
    editor.settle();
    let plain = editor.screenshot("mount-none.ppm");
    editor.press("Width");
    let [from, to] = [0.05, 0.6].map(|share| editor.slider(share));
    editor.drag(from, to);
    editor.settle();
    assert!(editor.ui.state.edit.get(Tool::Border) > 5.0);
    assert!(editor.screenshot("mount-border.ppm") != plain);
    editor.press("Tears & folds");
    assert!(!editor.ready("Fold wear"), "nothing is folded");
    editor.press("Folds");
    editor.settle();
    assert_eq!(editor.ui.state.sheet, Some(Sheet::Folds));
    editor.screenshot("mount-folds.ppm");
    editor.press("Quarter");
    editor.settle();
    assert_eq!(editor.ui.state.tool, Tool::FoldWear);
    let folded = editor.screenshot("mount-quarter.ppm");
    // The same fold again is another one.
    editor.ui.state.fold(2);
    editor.settle();
    assert!(editor.screenshot("mount-again.ppm") != folded);
    assert!(editor.ready("Fold wear"));
    // The left end of the sheet in full size.
    editor.full_size([0.0, 800.0]);
    let view = editor.settle().view;
    assert_eq!(view.scale, 1.0);
    let screen = editor.screenshot("mount-close.ppm");
    let edit = editor.ui.state.edit.clone();
    let (rgb, file) = export(&mut editor, &edit, "mount");
    if let Some(folder) = std::env::var_os("GRAINLEGIT_SCREENS") {
        std::fs::write(std::path::Path::new(&folder).join("export.png"), file).unwrap();
    }
    let [width, height] = edit.framed([3200, 2400]);
    assert_eq!(rgb.len(), width as usize * height as usize * 3);
    let [left, top] = [0, 1].map(|i| (view.center[i] - SIZE[i] as f32 / 2.0).round() as i32);
    assert!(left < 100, "the border is not in view: {left}");
    let mut worst = 0;
    for y in 500..1300 {
        for x in 0.max(-left)..SIZE[0] as i32 {
            for channel in 0..3 {
                let shown = screen[((y * SIZE[0] as i32 + x) * 4 + channel) as usize];
                let at = ((top + y) * width as i32 + left + x) * 3 + channel;
                worst = worst.max(shown.abs_diff(rgb[at as usize]));
            }
        }
    }
    assert!(worst <= 2, "{worst}");
}

#[test]
fn a_print_gets_old_where_it_was_kept() {
    let mut editor = Editor::new(chart([2400, 3200]));
    let mut edit = printed();
    edit.paper = PAPERS
        .iter()
        .position(|paper| paper.id == "platinum")
        .unwrap()
        + 1;
    editor.ui.state.commit(edit.clone());
    editor.press("Table");
    editor.press("Dust & age");
    editor.settle();
    assert!(
        !editor.offers("Aging"),
        "it has no gelatin, and does not fade"
    );
    edit.paper = PAPERS
        .iter()
        .position(|paper| paper.id == "cinema")
        .unwrap()
        + 1;
    edit.set(Tool::Border, 10.0);
    editor.ui.state.commit(edit);
    editor.settle();
    editor.rewind();
    let new = editor.screenshot("age-new.ppm");
    assert!(editor.offers("Age") && !editor.ready("Age"));
    editor.press("Aging");
    editor.settle();
    editor.screenshot("aging.ppm");
    editor.press("Stuck to glass");
    editor.settle();
    assert_eq!(editor.ui.state.tool, Tool::Age);
    assert!(editor.ready("Age") && !editor.ready("Yellowing depth"));
    let glass = editor.screenshot("age-glass.ppm");
    assert!(glass != new);
    // The same again sticks elsewhere.
    editor.ui.state.set_aging(1);
    editor.settle();
    assert!(editor.screenshot("age-glass-again.ppm") != glass);
    editor.press("Aging");
    editor.settle();
    editor.press("Old album");
    editor.settle();
    assert!(editor.ready("Yellowing depth"));
    let album = editor.screenshot("age-album.ppm");
    editor.press("Age");
    let [from, to] = [0.5, 0.95].map(|share| editor.slider(share));
    editor.drag(from, to);
    editor.settle();
    assert!(editor.ui.state.edit.get(Tool::Age) > 0.8);
    assert!(editor.screenshot("age-album-old.ppm") != album);
    let mut edit = editor.ui.state.edit.clone();
    assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));

    // Cloth gets old in one way, so it has no choice. It is new until its own slider moves, however
    // old the paper was.
    edit.paper = PAPERS.iter().position(|paper| paper.id == "linen").unwrap() + 1;
    editor.ui.state.commit(edit);
    editor.settle();
    assert!(!editor.offers("Aging") && !editor.offers("Yellowing depth"));
    assert!(editor.ready("Age") && !editor.ready("Fading depth"));
    assert_eq!(editor.ui.state.edit.native().mount.age, 0.0);
    let new = editor.screenshot("age-linen-new.ppm");
    editor.press("Age");
    let [from, to] = [0.0, 0.8].map(|share| editor.slider(share));
    editor.drag(from, to);
    editor.settle();
    assert!(editor.ui.state.edit.native().mount.age > 0.7);
    assert!(editor.screenshot("age-linen.ppm") != new);
    // Back at the start, it is as new.
    let mut edit = editor.ui.state.edit.clone();
    assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));
    edit.set(Tool::ClothAge, 0.0);
    editor.ui.state.commit(edit);
    editor.settle();
    // Only the photo, since the controls moved on.
    let photo = 4 * (SIZE[0] * SIZE[1] / 2) as usize;
    assert!(editor.screenshot("age-linen-again.ppm")[..photo] == new[..photo]);
}

#[test]
fn every_move_of_the_slider_tears_the_print_in_other_ways() {
    let mut editor = Editor::new(chart([1500, 2000]));
    let mut edit = printed();
    editor.ui.state.commit(edit.clone());
    editor.press("Table");
    editor.press("Tears & folds");
    assert!(!editor.ready("Big tears"), "without a border");
    edit.set(Tool::Border, 12.0);
    editor.ui.state.commit(edit.clone());
    editor.settle();
    editor.rewind();
    editor.press("Big tears");
    assert_eq!(editor.ui.state.edit.get(Tool::Tears), 1.0);
    let ruler = editor.panel().y + 30.0 * DENSITY;
    let mut seen = Vec::new();
    // There and back, and back to where it was.
    editor.touch(Touch::Down, 1, [540.0, ruler]);
    for step in (0..=40).chain((0..40).rev()) {
        let x = 540.0 + 10.0 * step as f32;
        editor.touch(Touch::Move, 1, [x, ruler]);
        let edit = &editor.ui.state.edit;
        let count = edit.get(Tool::Tears);
        assert_eq!(count.fract(), 0.0);
        let now = (count, edit.mounted.torn);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    let shown = editor.ui.state.edit.clone();
    editor.touch(Touch::Up, 1, [540.0, ruler]);
    // Lifting the finger keeps what it shows.
    assert_eq!(editor.ui.state.edit, shown);
    assert!(seen.len() > 4, "{seen:?}");
    let mut rolls: Vec<_> = seen.iter().map(|(_, torn)| *torn).collect();
    rolls.dedup();
    assert_eq!(rolls.len(), seen.len(), "a stop kept its tears: {seen:?}");
    // The same number again, in another drag, tears it differently.
    let before = editor.screenshot("tears-one.ppm");
    editor.touch(Touch::Down, 1, [540.0, ruler]);
    for x in [560.0, 580.0, 540.0] {
        editor.touch(Touch::Move, 1, [x, ruler]);
    }
    editor.touch(Touch::Up, 1, [540.0, ruler]);
    editor.settle();
    let again = &editor.ui.state.edit;
    assert_eq!(again.get(Tool::Tears), shown.get(Tool::Tears));
    assert_ne!(again.mounted.torn, shown.mounted.torn);
    assert!(editor.screenshot("tears-two.ppm") != before);
    // Each drag is one step to undo.
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit, shown);
    editor.ui.state.undo();
    assert_eq!(editor.ui.state.edit, edit);
}

#[test]
fn a_border_of_zero_turns_its_simulation_off() {
    let mut editor = Editor::new(chart([1500, 2000]));
    let frame = [1500, 2000];
    let mut edit = printed();
    edit.paper = PAPERS.iter().position(|paper| paper.id == "linen").unwrap() + 1;
    let (plain, _) = export(&mut editor, &edit, "off-plain");
    // What belongs to the border changes nothing without one.
    edit.mounted.exposed = true;
    assert!(export(&mut editor, &edit, "off").0 == plain);
    // A fold still shows, in a picture of the same size.
    edit.mounted.folds = 1;
    assert_eq!(edit.framed(frame), frame);
    let (folded, _) = export(&mut editor, &edit, "off-folded");
    assert_eq!(folded.len(), plain.len());
    assert!(folded != plain);
    let corner = |rgb: &[u8]| rgb[..30].to_vec();
    let apart = corner(&folded).into_iter().zip(corner(&plain));
    assert!(
        apart.map(|(a, b)| a.abs_diff(b)).max() < Some(24),
        "no edge"
    );
    assert_eq!(Tool::Border.display(0.0), "Off");
}

#[test]
fn crops_may_reach_past_the_photo() {
    let mut editor = Editor::new(chart([1500, 2000]));
    let mut edit = printed();
    edit.geometry.constrain = false;
    edit.geometry.straighten = 30.0;
    let (rgb, _) = export(&mut editor, &edit, "corners");
    // The corner is empty, and all of it was exported. Black mirrors a little of the window.
    assert!(rgb[..3].iter().all(|v| *v < 64), "{:?}", &rgb[..3]);
}

#[test]
fn a_cancelled_export_leaves_no_files() {
    let editor = Editor::new(chart([1500, 2000]));
    let folder = std::env::temp_dir().join(format!("grainlegit-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let edit = printed();
    let export = editor.engine.export(edit.native(), &edit.geometry).unwrap();
    let tiles = std::cell::Cell::new(0);
    let job = Job {
        source: editor.source.as_ref(),
        geometry: edit.geometry,
        edit: edit.native(),
        seed: 1,
        cancelled: &|| tiles.get() == 2,
        progress: &|_| {},
    };
    let result = job.run(&folder.join("photo.jpg"), &mut |inner, detail| {
        tiles.set(tiles.get() + 1);
        editor.engine.tile(&export, inner, &detail)
    });
    assert_eq!(result, Err(CANCELLED.into()));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    std::fs::remove_dir(folder).unwrap();
}

impl Editor {
    /// Loads the pictures that the gallery wants, each in its own colour.
    fn load_pictures(&mut self) -> usize {
        self.ui.scene();
        let wanted = self.ui.gallery.take_wanted();
        for picture in &wanted {
            let id = picture.id as u8;
            let color = [id.wrapping_mul(67), id.wrapping_mul(29), 120, 255];
            assert!(self.ui.gallery.loaded(*picture));
            let rgba = color.repeat((PICTURE_EDGE * PICTURE_EDGE) as usize);
            self.engine.set_picture(picture.layer, &rgba);
        }
        wanted.len()
    }
}

#[test]
fn the_gallery_scrolls_and_opens_photos() {
    let mut editor = Editor::new(chart(SIZE));
    let photos = (0..2000).map(|id| Shot {
        id,
        day: 20_000 - id / 7,
    });
    let gallery = &mut editor.ui.gallery;
    gallery.set_photos(Access::Partial, photos.collect(), 20_000);
    gallery.set_edited(vec![3]);
    editor.ui.browse();
    editor.settle();
    let loaded = editor.load_pictures();
    assert!((12..60).contains(&loaded), "{loaded} pictures");
    editor.screenshot("gallery.ppm");
    let choose = editor.find("Choose more").unwrap();
    editor.tap(choose);
    assert_eq!(editor.ui.take_requests(), [Request::Allow]);

    // A fling moves on after the finger, and the next touch only stops it.
    editor.touch(Touch::Down, 1, [500.0, 1500.0]);
    for step in 1..=10 {
        editor.touch(Touch::Move, 1, [500.0, 1500.0 - 90.0 * step as f32]);
    }
    editor.touch(Touch::Up, 1, [500.0, 600.0]);
    assert!(editor.ui.gallery.scroll.moving());
    editor.tap([500.0, 1000.0]);
    assert!(!editor.ui.gallery.scroll.moving());
    assert_eq!(editor.ui.take_requests(), []);
    assert!(editor.load_pictures() > 0);
    editor.settle();
    editor.screenshot("gallery-scrolled.ppm");
    editor.drag([500.0, 600.0], [500.0, 2100.0]);

    // The first day has photos 0 to 6, in two rows.
    editor.settle();
    let [_, today] = editor.find("Today").expect("back at the top");
    editor.tap([700.0, today + 60.0 * DENSITY]);
    assert_eq!(editor.ui.take_requests(), [Request::Open(2)]);

    for gone in ["Photos", "Edited"] {
        assert_eq!(editor.find(gone), None);
    }
    assert!(!editor.ui.back(), "the photos are the first screen");
}

impl Editor {
    /// Rests a finger for a while.
    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / 0.01).round() as usize {
            self.time += 0.01;
            self.ui.tick(self.time);
            self.ui.scene();
        }
    }
}

#[test]
fn photos_are_picked_by_holding_and_dragging() {
    let mut editor = Editor::new(chart(SIZE));
    // Seven photos a day, in rows of four and three.
    let photos = (0..2000).map(|id| Shot {
        id,
        day: 20_000 - id / 7,
    });
    editor
        .ui
        .gallery
        .set_photos(Access::Full, photos.collect(), 20_000);
    editor.ui.gallery.set_place(
        20_000,
        Some("Netherlands, Amsterdam and a very long name".into()),
    );
    editor.ui.browse();
    editor.settle();
    editor.load_pictures();
    assert!(!editor.ui.gallery.take_unplaced().is_empty());
    let [_, today] = editor.find("Today").unwrap();
    let cell = SIZE[0] as f32 / 4.0;
    let at = |column: f32, row: f32| {
        let top = today + 15.0 * DENSITY;
        [(column + 0.5) * cell, top + (row + 0.5) * cell]
    };
    // A short touch does not pick, a long one does and opens nothing.
    editor.touch(Touch::Down, 1, at(1.0, 0.0));
    editor.wait(0.2);
    assert!(!editor.ui.gallery.picking());
    editor.wait(0.3);
    assert_eq!(editor.ui.gallery.picked(), [1]);
    editor.touch(Touch::Move, 1, at(2.0, 1.0));
    assert_eq!(editor.ui.gallery.picked(), [1, 2, 3, 4, 5, 6]);
    editor.touch(Touch::Move, 1, at(3.0, 0.0));
    editor.touch(Touch::Up, 1, at(3.0, 0.0));
    assert_eq!(editor.ui.gallery.picked(), [1, 2, 3]);
    assert_eq!(editor.ui.take_requests(), []);
    let ticks = editor.ui.take_haptics();
    assert_eq!(ticks, [Haptic::Hold, Haptic::Tick, Haptic::Tick]);
    editor.settle();
    editor.screenshot("picking.ppm");

    // Taps now pick, and a drag that starts on a picked photo drops.
    editor.tap(at(0.0, 1.0));
    editor.tap(at(1.0, 0.0));
    assert_eq!(editor.ui.gallery.picked(), [2, 3, 4]);
    editor.touch(Touch::Down, 1, at(3.0, 0.0));
    editor.wait(0.5);
    editor.touch(Touch::Move, 1, at(1.0, 1.0));
    editor.touch(Touch::Up, 1, at(1.0, 1.0));
    assert_eq!(editor.ui.gallery.picked(), [2]);
    // The buttons cover the first day until it is pulled down.
    editor.drag([500.0, 1200.0], [500.0, 1600.0]);
    editor.settle();
    let [_, lower] = editor.find("Today").unwrap();
    assert!(lower > today + 40.0 * DENSITY);
    editor.screenshot("picking-lower.ppm");
    editor.tap([at(0.0, 0.0)[0], lower]);
    assert_eq!(editor.ui.gallery.picked(), [0, 1, 2, 3, 4, 5, 6]);
    let share = editor.find("Share").unwrap();
    editor.tap(share);
    let delete = editor.find("Delete").unwrap();
    editor.tap(delete);
    let ids: Vec<i64> = (0..7).collect();
    assert_eq!(
        editor.ui.take_requests(),
        [Request::Share(ids.clone()), Request::Delete(ids)]
    );
    editor.tap([at(0.0, 0.0)[0], lower]);
    assert!(editor.ui.gallery.picked().is_empty());
    let all = editor.find("Select all").unwrap();
    editor.tap(all);
    assert_eq!(editor.ui.gallery.picked().len(), 2000);
    assert!(editor.ui.back());
    assert!(!editor.ui.gallery.picking());
    editor.settle();

    // At the bottom edge the list moves on under the finger.
    editor.touch(Touch::Down, 1, at(0.0, 0.0));
    editor.wait(0.5);
    editor.touch(Touch::Move, 1, [600.0, SIZE[1] as f32 - 10.0]);
    editor.wait(1.0);
    editor.touch(Touch::Up, 1, [600.0, SIZE[1] as f32 - 10.0]);
    assert!(editor.ui.gallery.picked().len() > 40);
    assert!(editor.ui.back());
}

#[test]
fn a_bar_at_the_side_jumps_through_the_gallery() {
    let mut editor = Editor::new(chart(SIZE));
    let photos = (0..2000).map(|id| Shot {
        id,
        day: 20_000 - id / 7,
    });
    let gallery = &mut editor.ui.gallery;
    gallery.set_photos(Access::Full, photos.collect(), 20_000);
    editor.ui.browse();
    editor.settle();
    // It is away while nothing moves, and photos there can be tapped.
    let right = SIZE[0] as f32 - 20.0;
    editor.drag([500.0, 1500.0], [500.0, 1000.0]);
    editor.wait(0.1);
    editor.touch(Touch::Down, 1, [right, 300.0]);
    editor.touch(Touch::Move, 1, [right, SIZE[1] as f32]);
    editor.wait(0.1);
    editor.load_pictures();
    editor.screenshot("bar.ppm");
    editor.touch(Touch::Up, 1, [right, SIZE[1] as f32]);
    let scroll = editor.ui.gallery.scroll;
    assert_eq!(scroll.offset, scroll.limit);
    editor.touch(Touch::Down, 1, [right, 1500.0]);
    editor.touch(Touch::Move, 1, [right, 0.0]);
    editor.touch(Touch::Up, 1, [right, 0.0]);
    editor.settle();
    assert_eq!(editor.ui.gallery.scroll.offset, 0.0);
}

#[test]
fn saving_can_be_followed_cancelled_and_shared() {
    let mut editor = Editor::new(pictured());
    editor.ui.edit(Edit::default(), true);
    editor.ui.open(editor.source.size());
    editor.settle();
    let at = editor.find("Save").unwrap();
    editor.press("Save");
    editor.screenshot("save.ppm");
    let copy = editor.find("Save a copy").unwrap();
    editor.tap(copy);
    assert_eq!(editor.ui.take_requests(), [Request::Save]);
    editor.settle();
    editor.press("Save");
    let replace = editor.find("Replace original").unwrap();
    editor.tap(replace);
    assert_eq!(editor.ui.take_requests(), [Request::Replace]);
    editor.settle();
    editor.ui.set_notice(Some(Notice::Saving(0.4)));
    editor.settle();
    editor.screenshot("saving.ppm");
    // There is one export at a time.
    editor.tap(at);
    assert_eq!(editor.ui.take_requests(), []);
    let cancel = editor.find("Cancel").unwrap();
    editor.tap(cancel);
    assert_eq!(editor.ui.take_requests(), [Request::CancelSave]);
    editor.ui.set_notice(Some(Notice::Saved(7)));
    editor.settle();
    editor.screenshot("saved.ppm");
    let share = editor.find("Share").unwrap();
    editor.tap(share);
    assert_eq!(editor.ui.take_requests(), [Request::Share(vec![7])]);
}

#[test]
fn swipes_turn_to_the_photo_that_was_shown_beside() {
    let mut editor = Editor::new(chart(SIZE));
    editor.press("Adjust");
    // The next photo is wider, and edited.
    let next: Arc<dyn Source> = Arc::new(chart([3200, 2400]));
    let photo = Photo::load(next.clone(), 7).unwrap();
    let edit = natural().with(Tool::Exposure, 0.5);
    let frame = edit.framed(next.size());
    assert_ne!(frame, next.size(), "a border");
    editor
        .engine
        .page(2, &photo, &edit.native(), &edit.geometry)
        .unwrap();
    editor.ui.beside[1] = Some(Page {
        layer: Some(2),
        frame,
    });
    editor.settle();
    let before = editor.screenshot("swipe-before.ppm");

    // There is nothing before this photo, so it springs back.
    editor.drag([200.0, 700.0], [900.0, 700.0]);
    editor.settle();
    assert!(editor.screenshot("swipe-back.ppm") == before);

    editor.touch(Touch::Down, 1, [900.0, 700.0]);
    for step in 1..=10 {
        editor.touch(Touch::Move, 1, [900.0 - 50.0 * step as f32, 700.0]);
    }
    editor.frame(true);
    editor.screenshot("swiping.ppm");
    editor.touch(Touch::Up, 1, [400.0, 700.0]);
    while editor.ui.animating() {
        editor.frame(true);
        editor.time += 0.008;
        editor.ui.tick(editor.time);
    }
    assert_eq!(editor.ui.take_requests(), [Request::Turn(1)]);

    // Just before it landed, the page looked like the photo does once it is open.
    let glide = editor.screenshot("swipe-end.ppm");
    editor.ui.turn(edit, true);
    editor.engine.open(&photo).unwrap();
    editor.ui.open(next.size());
    editor.source = next;
    editor.settle();
    let opened = editor.screenshot("swiped.ppm");
    // Above the controls.
    let rows = SIZE[0] as usize * 4 * 250..SIZE[0] as usize * 4 * 1500;
    let differences = glide[rows.clone()].iter().zip(&opened[rows]);
    let total: u64 = differences.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = total as f64 / (SIZE[0] * 1250 * 4) as f64;
    println!("mean difference {mean:.3}");
    // The glide ends within a pixel, and a whole one would make this 1.8.
    assert!(mean < 1.8, "the photo jumps when it opens: {mean}");
}

/// A flat photo at white, whose right half was really four times brighter.
struct Bright(Memory);

impl Source for Bright {
    fn size(&self) -> [u32; 2] {
        self.0.size()
    }

    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
        self.0.decode(region, extent)
    }

    fn gain(&self) -> Option<Gain> {
        let pixel = |i: u32| {
            if i % 60 < 30 {
                [0, 0, 0, 255]
            } else {
                [255; 4]
            }
        };
        Some(Gain {
            extent: [60, 80],
            rgba: (0..60 * 80).flat_map(pixel).collect(),
            ratios: [1.0, 1.0, 1.0, 4.0, 4.0, 4.0, 1.0, 1.0, 1.0],
        })
    }
}

#[test]
fn hdr_highlights_look_the_same_everywhere() {
    let size = [2400, 3200];
    let rgba = [250, 250, 250, 255].repeat(2400 * 3200);
    let mut editor = Editor::new(Bright(Memory { size, rgba }));
    let mut edit = printed().with(Tool::Exposure, -2.0);
    edit.set(Tool::Grain, 0.0);
    // Its relief shows at full size, and would hide the light of single pixels.
    edit.set(Tool::PaperTexture, 0.0);
    // A lamp is not as bright everywhere, so without paper.
    edit.paper = 0;
    edit.geometry.turns = 1;
    editor.ui.state.commit(edit.clone());
    editor.settle();
    let at = |rgba: &[u8], x: usize, y: usize| rgba[(y * SIZE[0] as usize + x) * 4 + 1];
    // After a quarter turn the bright half is at the bottom.
    let area = editor.ui.scene().view;
    let middle = (SIZE[1] as f32 / 2.0 + (1200.0 - area.center[1]) * area.scale) as usize;
    let fit = editor.screenshot("hdr.ppm");
    let [dark, bright] = [middle - 200, middle + 200].map(|y| at(&fit, 540, y));
    assert!(bright > dark + 40, "{dark} and {bright}");
    let (rgb, _) = export(&mut editor, &edit, "hdr");
    let [low, high] = [300, 2100].map(|y| rgb[(y * 3200 + 1600) * 3 + 1]);
    assert!(
        low.abs_diff(dark) <= 2 && high.abs_diff(bright) <= 2,
        "{low} and {high}"
    );
    editor.full_size([540.0, 800.0]);
    let view = editor.settle().view;
    assert_eq!(view.scale, 1.0);
    let edge = (SIZE[1] as f32 / 2.0 + 1200.0 - view.center[1]) as usize;
    let full = editor.screenshot("hdr-full.ppm");
    let [low, high] = [edge - 200, edge + 200].map(|y| at(&full, 540, y));
    assert!(
        low.abs_diff(dark) <= 2 && high.abs_diff(bright) <= 2,
        "{low} and {high}"
    );
}

#[test]
fn photos_of_a_camera_are_picked_and_downloaded() {
    let mut editor = Editor::new(chart(SIZE));
    let shots = |count| {
        (0..count).map(|id| Shot {
            id,
            day: 20_000 - id / 7,
        })
    };
    let gallery = &mut editor.ui.gallery;
    gallery.set_photos(Access::Full, shots(50).collect(), 20_000);
    editor.ui.browse();
    editor.settle();
    editor.load_pictures();
    editor.screenshot("camera-button.ppm");
    let button = editor.find("Camera").unwrap();
    editor.tap(button);
    assert_eq!(editor.ui.take_requests(), [Request::OpenCamera]);
    editor.settle();
    assert!(editor.find("Looking for your camera…").is_some());
    editor.screenshot("camera-looking.ppm");
    for (status, title) in [
        (Status::New, "Step 1 of 3: pair your camera"),
        (Status::Comparing, "Step 2 of 3: compare the code"),
        (Status::Approving, "Step 3 of 3: join the camera's Wi-Fi"),
        (Status::Pairing("1652".into()), "Does the camera show 1652?"),
        (Status::Taken, "The camera is paired with another device"),
        (Status::Failed("It broke".into()), "Trying again…"),
    ] {
        editor.ui.camera.set_status(status);
        editor.settle();
        assert!(editor.find(title).is_some(), "{title}");
    }

    let camera = &mut editor.ui.camera;
    camera.set_status(Status::Ready("NIKON ZR".into()));
    camera.set_photos(Access::Full, shots(30).collect(), 20_000);
    camera.set_edited(vec![1]);
    editor.settle();
    let wanted = editor.ui.camera.take_wanted();
    assert!(wanted.len() >= 20, "{} pictures", wanted.len());
    for picture in wanted {
        assert!(editor.ui.camera.loaded(picture));
        let rgba =
            [90, 60, picture.id as u8 * 8, 255].repeat((PICTURE_EDGE * PICTURE_EDGE) as usize);
        editor.engine.set_picture(picture.layer, &rgba);
    }
    assert!(editor.find("NIKON ZR").is_some());
    let [_, today] = editor.find("Today").unwrap();
    let cell = SIZE[0] as f32 / 4.0;
    for column in [0.5, 1.5] {
        editor.tap([column * cell, today + 60.0 * DENSITY]);
    }
    editor.settle();
    assert!(editor.find("2 selected").is_some());
    editor.screenshot("camera-picked.ppm");
    let button = editor.find("Download").unwrap();
    editor.tap(button);
    assert_eq!(editor.ui.take_requests(), [Request::Download(vec![0, 1])]);

    editor.ui.set_notice(Some(Notice::Downloading(1, 2, 0.6)));
    editor.settle();
    assert!(editor.find("Downloading 2 of 2… 60%").is_some());
    editor.screenshot("camera-downloading.ppm");
    let button = editor.find("Cancel").unwrap();
    editor.tap(button);
    assert_eq!(editor.ui.take_requests(), [Request::CancelDownload]);

    // One photo opens in the editor, which leaves the camera, and so does Back.
    editor.ui.set_notice(Some(Notice::Downloaded(vec![77])));
    editor.settle();
    let button = editor.find("Edit").unwrap();
    editor.tap(button);
    assert_eq!(editor.ui.take_requests(), [Request::Open(77)]);
    assert!(editor.ui.back());
    assert_eq!(editor.ui.take_requests(), [Request::CloseCamera]);
    assert!(!editor.ui.on_camera() && !editor.ui.back());
    // The phone's pictures load again, as the camera's were in their place.
    assert!(editor.load_pictures() > 0);
}
