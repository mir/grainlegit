//! Runs the editor offscreen on the Mac's GPU, with synthetic touches.
#![cfg(target_os = "macos")]

use grainlegit_app::edit::{Edit, Tool};
use grainlegit_app::engine::{Engine, Grain};
use grainlegit_app::export::Job;
use grainlegit_app::gallery::{Access, PICTURE_EDGE, Shot};
use grainlegit_app::geometry::Geometry;
use grainlegit_app::geometry::Layout;
use grainlegit_app::haptics::Haptic;
use grainlegit_app::photo::{self, Memory, Photo, Source};
use grainlegit_app::removal::{Baked, Remover, SIDE, overview};
use grainlegit_app::retouch::{Retouch, Store};
use grainlegit_app::scene::{Paint, Rect, Scene};
use grainlegit_app::selection::Segmentation;
use grainlegit_app::state::{Mode, Panel, Sheet};
use grainlegit_app::ui::{Notice, Page, Request, Touch, Ui};
use grainlegit_renderer::{Gain, jpeg::CANCELLED};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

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
    store: Arc<Store>,
    folder: PathBuf,
    screen: wgpu::Texture,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Editor {
    fn new(photo: impl Source + 'static) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        // Every test has its own patches.
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let folder = format!("grainlegit-patches-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let store = Arc::new(Store::new(folder.clone()));
        let mut engine = Engine::new(&adapter, format, store.clone(), None).unwrap();
        let mut ui = Ui::default();
        ui.resize(SIZE, DENSITY, [90.0, 40.0]);
        let source: Arc<dyn Source> = Arc::new(photo);
        engine.open(&Photo::load(source.clone(), 1).unwrap());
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
            store,
            folder,
            screen,
        }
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
                let sample = photo::sample(
                    self.source.as_ref(),
                    &geometry,
                    &self.ui.state.edit.retouches,
                    at,
                    &|read| self.engine.read(&read),
                );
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
    editor.touch(Touch::Move, 1, [100.0, 900.0]);
    editor.touch(Touch::Move, 2, [980.0, 900.0]);
    editor.touch(Touch::Up, 1, [100.0, 900.0]);
    editor.touch(Touch::Up, 2, [980.0, 900.0]);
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
    let mut edit = Edit::default();
    edit.set(Tool::Grain, 0.0);
    editor.ui.state.commit(edit);
    editor.touch(Touch::Down, 1, [530.0, 800.0]);
    editor.touch(Touch::Down, 2, [550.0, 800.0]);
    editor.touch(Touch::Move, 1, [40.0, 800.0]);
    editor.touch(Touch::Move, 2, [1040.0, 800.0]);
    editor.touch(Touch::Up, 1, [40.0, 800.0]);
    editor.touch(Touch::Up, 2, [1040.0, 800.0]);
    assert_eq!(editor.settle().view.scale, 1.0);
    let rgba = editor.screenshot("full-size.ppm");
    let row = 800 * SIZE[0] as usize;
    for x in 300..700 {
        let [a, b] = [0, 1].map(|next| rgba[(row + x + next) * 4]);
        assert!(a.abs_diff(b) > 150, "{a} beside {b} at {x}");
    }
}

#[test]
fn crop_is_a_draft_until_applied() {
    let mut editor = Editor::new(pictured());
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
    editor.press("Kodak Portra 400");
    editor.settle();
    assert_eq!(editor.ui.state.sheet, None);
    assert_eq!(editor.ui.state.edit.stock, 1);
    assert!(editor.screenshot("portra.ppm") != before);
}

#[test]
fn curves_change_the_photo_and_cancel_restores_it() {
    let mut editor = Editor::new(chart(SIZE));
    editor.settle();
    let (before, _) = patch(&editor.screenshot("curve-before.ppm"));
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
    editor.settle();
    editor.screenshot("adjust.ppm");
    editor.press("Lens");
    editor.settle();
    assert_eq!(editor.ui.state.panel, Panel::Lens);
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

/// Exports an edit, and returns the RGB pixels that went into the JPEG, and the JPEG.
fn export(editor: &mut Editor, edit: &Edit, name: &str) -> (Vec<u8>, Vec<u8>) {
    let path = std::env::temp_dir().join(format!("grainlegit-{name}-{}.jpg", std::process::id()));
    let native = edit.native();
    let export = editor
        .engine
        .export(native, &edit.geometry, &edit.retouches)
        .unwrap();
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
    let mut rgb = vec![0; size[0] as usize * size[1] as usize * 3];
    for ([left, top, right, _], tile) in parts {
        let bytes = (right - left) as usize * 3;
        for (row, pixels) in tile.chunks_exact(bytes).enumerate() {
            let at = ((top as usize + row) * size[0] as usize + left as usize) * 3;
            rgb[at..at + bytes].copy_from_slice(pixels);
        }
    }
    let jpeg = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(!path.with_extension("rows").exists());
    (rgb, jpeg)
}

#[test]
fn an_export_matches_the_full_size_view() {
    let mut editor = Editor::new(chart([2400, 3200]));
    let mut edit = Edit::default().with(Tool::Exposure, 0.4);
    edit.set(Tool::LensAperture, 1.4);
    edit.geometry.turns = 1;
    editor.ui.state.commit(edit.clone());
    editor.touch(Touch::Down, 1, [530.0, 800.0]);
    editor.touch(Touch::Down, 2, [550.0, 800.0]);
    editor.touch(Touch::Move, 1, [0.0, 800.0]);
    editor.touch(Touch::Move, 2, [1079.0, 800.0]);
    editor.touch(Touch::Up, 1, [0.0, 800.0]);
    editor.touch(Touch::Up, 2, [1079.0, 800.0]);
    let view = editor.settle().view;
    assert_eq!(view.scale, 1.0);
    let screen = editor.screenshot("before-export.ppm");
    let (rgb, jpeg) = export(&mut editor, &edit, "view");
    assert_eq!(rgb.len(), 3200 * 2400 * 3);
    let [left, top] = [0, 1].map(|i| (view.center[i] - SIZE[i] as f32 / 2.0).round() as i32);
    let mut worst = 0;
    for y in 500..1500 {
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
fn crops_may_reach_past_the_photo() {
    let mut editor = Editor::new(chart([1500, 2000]));
    let mut edit = Edit::default();
    edit.geometry.constrain = false;
    edit.geometry.straighten = 30.0;
    let (rgb, _) = export(&mut editor, &edit, "corners");
    // The corner is empty, and all of it was exported.
    assert!(rgb[..3].iter().all(|v| *v < 40), "{:?}", &rgb[..3]);
}

#[test]
fn a_cancelled_export_leaves_no_files() {
    let mut editor = Editor::new(chart([1500, 2000]));
    let folder = std::env::temp_dir().join(format!("grainlegit-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let edit = Edit::default();
    let export = editor
        .engine
        .export(edit.native(), &edit.geometry, &[])
        .unwrap();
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
    assert!(editor.ui.gallery.moving());
    editor.tap([500.0, 1000.0]);
    assert!(!editor.ui.gallery.moving());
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

    editor.press("Edited");
    editor.screenshot("edited.ppm");
    assert!(editor.ui.back());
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
        let top = today + 23.0 * DENSITY;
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
    editor.tap([at(0.0, 0.0)[0], today]);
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
    editor.tap([at(0.0, 0.0)[0], today]);
    assert!(editor.ui.gallery.picked().is_empty());
    let all = editor.find("Select all").unwrap();
    editor.tap(all);
    assert_eq!(editor.ui.gallery.picked().len(), 2000);
    assert!(editor.ui.back());
    assert!(!editor.ui.gallery.picking());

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
    let scroll = *editor.ui.gallery.scroll();
    assert_eq!(scroll.offset, scroll.limit);
    editor.settle();
    // The tab returns to the top.
    let photos = editor.find("Photos").unwrap();
    editor.tap(photos);
    editor.settle();
    assert_eq!(editor.ui.gallery.scroll().offset, 0.0);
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
    // The next photo is wider, and edited.
    let next: Arc<dyn Source> = Arc::new(chart([3200, 2400]));
    let photo = Photo::load(next.clone(), 7).unwrap();
    let edit = Edit::default().with(Tool::Exposure, 0.5);
    editor
        .engine
        .page(2, &photo, &edit.native(), &edit.geometry, &[])
        .unwrap();
    editor.ui.beside[1] = Some(Page {
        layer: Some(2),
        frame: next.size(),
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
    editor.engine.open(&photo);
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
    let mut edit = Edit::default().with(Tool::Exposure, -2.0);
    edit.set(Tool::Grain, 0.0);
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
    editor.touch(Touch::Down, 1, [530.0, 800.0]);
    editor.touch(Touch::Down, 2, [550.0, 800.0]);
    editor.touch(Touch::Move, 1, [0.0, 800.0]);
    editor.touch(Touch::Move, 2, [1079.0, 800.0]);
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

/// Noisy grey with a red square from 700 to 820 across and 900 to 1020 down.
fn lonely_square() -> Memory {
    let size = [1500, 2000];
    let mut random = 1_u32;
    let mut rgba = Vec::new();
    for y in 0..size[1] {
        for x in 0..size[0] {
            // The sum of several numbers is close to a normal distribution.
            let mut noise = 0;
            for _ in 0..4 {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                noise += (random >> 28) as i32;
            }
            let grey = (120 + (noise - 30) / 2) as u8;
            let red = (700..820).contains(&x) && (900..1020).contains(&y);
            let [r, g, b] = if red { [220, 20, 20] } else { [grey; 3] };
            rgba.extend([r, g, b, 255]);
        }
    }
    Memory { size, rgba }
}

impl Editor {
    fn layout(&self) -> Layout {
        Layout::new(self.source.size(), &self.ui.state.edit.geometry)
    }

    /// Where a pixel of the photo is on the screen.
    fn on_screen(&mut self, photo: [f64; 2]) -> [f32; 2] {
        let view = self.ui.scene().view;
        let frame = self.layout().to_photo.inverse().map(photo);
        [0, 1].map(|i| (frame[i] as f32 - view.center[i]) * view.scale + SIZE[i] as f32 / 2.0)
    }

    /// Does what the app would for a removal, with a model that fills everything with grey.
    fn remove(&mut self, refine: bool, baked: Option<Baked>) -> Retouch {
        let at = self.find("Remove").unwrap();
        self.tap(at);
        self.ui.take_requests();
        let erase = self.ui.state.erase.as_ref().unwrap();
        let number = erase.number;
        let remover = Remover {
            source: self.source.as_ref(),
            layout: self.layout(),
            baked,
            store: &self.store,
            read: &|read| self.engine.read(&read),
        };
        let bounds = erase.selection.bounds.unwrap();
        let prepared = remover
            .prepare(&erase.selection.mask, bounds, &erase.draft)
            .unwrap();
        let red = |p: &[u8]| p[0] > p[1] + 60;
        for (index, pixel) in prepared.rgb.chunks_exact(3).enumerate() {
            assert!(!red(pixel) || prepared.hole[index], "red beside the hole");
        }
        let mut fill = prepared.rgb.clone();
        for (pixel, _) in fill
            .chunks_exact_mut(3)
            .zip(&prepared.hole)
            .filter(|p| *p.1)
        {
            pixel.fill(120);
        }
        assert_eq!(fill.len(), SIDE * SIDE * 3);
        let quick = remover.keep(&prepared, &fill, "grey", false).unwrap();
        let better = refine.then(|| remover.keep(&prepared, &fill, "grey", true).unwrap());
        self.ui.filled(number, Ok(quick.clone()), refine);
        if let Some(better) = &better {
            self.ui.refined(number, Ok(better.clone()));
        }
        better.unwrap_or(quick)
    }

    fn paint_over_the_square(&mut self) {
        let from = self.on_screen([710.0, 960.0]);
        let to = self.on_screen([810.0, 960.0]);
        self.drag(from, to);
        self.settle();
    }
}

/// How many pixels of the screen are red.
fn reds(rgba: &[u8]) -> usize {
    let red = |p: &&[u8]| p[0] > 100 && p[0] > p[1].saturating_add(60);
    rgba.chunks_exact(4).filter(red).count()
}

#[test]
fn a_brushed_object_disappears_from_a_turned_photo() {
    let mut editor = Editor::new(lonely_square());
    editor.ui.state.edit.set(Tool::Grain, 0.0);
    editor.ui.state.edit.geometry.turns = 1;
    editor.ui.state.edit.geometry.flip_x = true;
    editor.ui.state.edit.geometry.size = [0.8, 0.7];
    editor.settle();
    let before = reds(&editor.screenshot("erase-before.ppm"));
    assert!(before > 5000, "{before}");
    editor.press("Erase");
    assert_eq!(editor.ui.state.mode, Some(Mode::Erase));
    let at = editor.slider(0.8);
    editor.tap(at);
    editor.settle();
    editor.paint_over_the_square();
    editor.screenshot("erase-selected.ppm");
    editor.remove(false, None);
    editor.settle();
    assert_eq!(reds(&editor.screenshot("erase-removed.ppm")), 0);

    // Undo brings it back, and a second removal can be applied.
    let undo = |editor: &mut Editor| {
        editor.tap([84.0 * DENSITY, 90.0 + 28.0 * DENSITY]);
        editor.settle();
    };
    undo(&mut editor);
    assert_eq!(reds(&editor.screenshot("erase-undone.ppm")), before);
    editor.paint_over_the_square();
    let retouch = editor.remove(false, None);
    editor.settle();
    editor.press("Apply");
    assert_eq!(editor.ui.state.mode, None);
    assert_eq!(editor.ui.state.edit.retouches, [retouch]);
    editor.settle();
    assert_eq!(reds(&editor.screenshot("erase-applied.ppm")), 0);
    let edit = editor.ui.state.edit.clone();
    assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));
    let (rgb, _) = export(&mut editor, &edit, "erased");
    assert!(rgb.chunks_exact(3).all(|p| p[0] < 100 || p[0] < p[1] + 60));
    editor.ui.state.undo();
    editor.settle();
    assert_eq!(reds(&editor.screenshot("erase-reverted.ppm")), before);
}

/// Mean and deviation of green where the square was, and beside it, in an export.
fn erased_grain(editor: &mut Editor) -> [(f64, f64); 2] {
    let edit = editor.ui.state.preview();
    let (rgb, _) = export(editor, &edit, "grain");
    [730..790, 1000..1060].map(|columns: std::ops::Range<usize>| {
        let values: Vec<f64> = (930..990)
            .flat_map(|y| columns.clone().map(move |x| (y * 1500 + x) * 3 + 1))
            .map(|index| rgb[index].into())
            .collect();
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>();
        (mean, (variance / values.len() as f64).sqrt())
    })
}

#[test]
fn a_refined_removal_has_the_grain_around_it() {
    for baked in [false, true] {
        let mut editor = Editor::new(lonely_square());
        editor.ui.state.edit.set(Tool::Grain, 0.0);
        editor.press("Erase");
        let at = editor.slider(0.8);
        editor.tap(at);
        editor.settle();
        editor.paint_over_the_square();
        let film = Edit::default().with(Tool::Grain, 2.0).native();
        let retouch = editor.remove(true, baked.then_some(Baked { film, seed: 7 }));
        assert_eq!(retouch.grain.is_some(), !baked);
        editor.settle();
        let [(mean, inside), (around, outside)] = erased_grain(&mut editor);
        println!("baked {baked}: {mean:.1} ± {inside:.2} in {around:.1} ± {outside:.2}");
        assert!((mean - around).abs() < 3.0);
        if baked {
            assert!(inside > 1.0);
        } else {
            assert!((0.7..1.4).contains(&(inside / outside)));
            editor.press("Detail");
            editor.press("Grain");
            let [(_, plain), _] = erased_grain(&mut editor);
            assert!(plain < 0.3 * outside, "{plain}");
        }
    }
}

#[test]
fn a_tap_selects_an_object() {
    let mut editor = Editor::new(lonely_square());
    editor.ui.can_find = true;
    editor.ui.state.edit.geometry.turns = 1;
    editor.settle();
    editor.press("Erase");
    let at = editor.on_screen([760.0, 960.0]);
    editor.tap(at);
    let requests = editor.ui.take_requests();
    let [Request::Find([x, y])] = requests[..] else {
        panic!("{requests:?}");
    };
    // The photo as the model gets it has the object where the finger was.
    let rgb = overview(
        editor.source.as_ref(),
        &editor.layout(),
        &[],
        100,
        &|read| editor.engine.read(&read),
    )
    .unwrap();
    let index = (y * 100.0) as usize * 100 + (x * 100.0) as usize;
    assert!(rgb[index * 3] > 150 && rgb[index * 3 + 1] < 80);

    // Waves show that it works, but not at once.
    let waves = |editor: &mut Editor| {
        let scene = editor.ui.scene();
        let waves = |item: &&_| {
            matches!(
                item,
                &&grainlegit_app::scene::Item {
                    paint: Paint::Waves { .. },
                    ..
                }
            )
        };
        scene.items.iter().filter(waves).count()
    };
    assert_eq!(waves(&mut editor), 0);
    for _ in 0..20 {
        editor.time += 0.016;
        editor.ui.tick(editor.time);
    }
    assert_eq!(waves(&mut editor), 1);
    assert!(editor.find("Finding object…").is_some());
    editor.frame(true);
    editor.screenshot("erase-finding.ppm");

    let number = editor.ui.state.erase.as_ref().unwrap().number;
    let logits = rgb
        .chunks_exact(3)
        .map(|p| if p[0] > p[1] + 60 { 8.0 } else { -8.0 });
    let found = Segmentation {
        size: 100,
        logits: logits.collect(),
        found: true,
    };
    editor.ui.found(number, Ok(found));
    editor.settle();
    let bounds = editor.ui.state.erase.as_ref().unwrap().selection.bounds;
    // Turned clockwise: across is 2000 less the row, and down is the column.
    let expected = [980, 700, 1100, 820];
    let close = |(a, b): (&u32, &u32)| a.abs_diff(*b) < 25;
    assert!(
        bounds.unwrap().iter().zip(&expected).all(close),
        "{bounds:?}"
    );
    editor.screenshot("erase-found.ppm");
    editor.press("Clear");
    assert!(editor.find("Finding object…").is_none());
    let none = Segmentation {
        size: 100,
        logits: vec![0.0; 10_000],
        found: false,
    };
    editor.ui.found(number, Ok(none));
    assert!(editor.find("No object found there. Try Brush.").is_some());
}

#[test]
fn osor_asks_for_its_licence_first() {
    let mut editor = Editor::new(chart(SIZE));
    editor.ui.osor = grainlegit_app::ui::Osor::Missing(None);
    editor.ui.license = "First line of the licence.\n\nIts second paragraph is much longer than the \
                         width of the screen, so it has to continue on another line.";
    editor.press("Erase");
    editor.screenshot("osor-missing.ppm");
    editor.press("Download OSOR · 4.3 GiB");
    assert!(editor.find("First line of the licence.").is_some());
    editor.screenshot("osor-licence.ppm");
    editor.press("Agree & download");
    assert_eq!(editor.ui.take_requests(), []);
    assert!(editor.find("OSOR 0%").is_some());
}
