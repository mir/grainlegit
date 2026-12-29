use crate::edit::{Edit, Lens};
use crate::gain::GainMap;
use crate::gpu::{LINEAR, wait_for};
use crate::memo::Memo;
use crate::mill;
use crate::mill::Make;
use crate::paper::{PAPERS, Paper};
use crate::pipeline::{Image, Pipeline};
use crate::present::{Photo, Presenter, View};
use crate::printer::Printer;
use crate::settings::{Clouds, Making, Negative, Printing, Scan, Settings, negative_stocks};

const SEED: u64 = 457;

/// Fails with where and how much two images differ, instead of all their bytes.
#[track_caller]
fn assert_same(actual: &[u8], expected: &[u8], width: u32, channels: usize, what: &str) {
    assert_close(actual, expected, 0, width, channels, what);
}

/// The same for images whose values may be this far apart.
#[track_caller]
fn assert_close(
    actual: &[u8],
    expected: &[u8],
    allowed: u8,
    width: u32,
    channels: usize,
    what: &str,
) {
    assert_eq!(actual.len(), expected.len(), "{what}: the sizes differ");
    let apart = |i: usize| actual[i].abs_diff(expected[i]);
    let different: Vec<usize> = (0..actual.len()).filter(|&i| apart(i) > allowed).collect();
    let Some(&first) = different.first() else {
        return;
    };
    let worst = different.iter().copied().max_by_key(|&i| apart(i));
    let pixel = |i: usize| {
        let start = i / channels * channels;
        let (x, y) = (i / channels % width as usize, i / channels / width as usize);
        let [actual, expected] = [actual, expected].map(|image| &image[start..start + channels]);
        format!("x {x}, y {y}: {actual:?} instead of {expected:?}")
    };
    panic!(
        "{what}: {} of {} values differ\n  first at {}\n  most at {}",
        different.len(),
        actual.len(),
        pixel(first),
        pixel(worst.unwrap_or(first)),
    );
}

#[test]
#[should_panic(
    expected = "crop: 2 of 12 values differ\n  first at x 1, y 0: [1, 5, 1] instead of \
                           [1, 1, 1]\n  most at x 0, y 1: [1, 1, 9] instead of [1, 1, 1]"
)]
fn a_failed_comparison_says_where() {
    let mut actual = [1; 12];
    actual[4] = 5;
    actual[8] = 9;
    assert_same(&actual, &[1; 12], 2, 3, "crop");
}

#[test]
fn adjustment_curve_interpolates_smoothly_without_overshoot() {
    {
        let film = metal();
        let rgba: Vec<_> = (0..=255u8).flat_map(|v| [v, v, v, 255]).collect();
        let mut image = film.upload([256, 1], [0, 0], 1024, &rgba).unwrap();
        let mut edit = Edit::default();
        edit.film.clouds.grain = 0.0;
        let red_knots = [0.0, 0.25, 0.875, 0.75, 1.0];
        for (knot, red) in edit.adjust.curves.iter_mut().zip(red_knots) {
            knot[1] = red;
        }

        let rgb = film
            .read_rgb(&mut image, &edit, [256, 1], SEED, [0, 0, 256, 1], None)
            .unwrap();

        let red = |input: usize| rgb[input * 3];
        assert_eq!(red(0), 0);
        assert_eq!(red(255), 255);
        assert!(red(64).abs_diff(64) <= 1);
        assert!(red(96).abs_diff(153) <= 1); // Linear interpolation would give 144.
        assert!(red(128).abs_diff(223) <= 1);
        assert!(red(191).abs_diff(191) <= 1);
        for input in 128..=191 {
            assert!((191..=223).contains(&red(input)));
            assert!(red(input) <= red(input - 1));
        }
        assert_eq!(&rgb[96 * 3 + 1..96 * 3 + 3], &[96, 96]);
    }
}

#[test]
fn stock_strength_blends_with_the_generic_profile() {
    {
        let film = metal();
        let rgba: Vec<_> = (0..=255u8).flat_map(|v| [v, 140, 255 - v, 255]).collect();
        let size = [256, 1];
        let mut image = film.upload(size, [0, 0], 1024, &rgba).unwrap();
        let mut edit = Edit::default();
        let mut render = |edit: &Edit| {
            film.read_rgb(&mut image, edit, size, SEED, [0, 0, 256, 1], None)
                .unwrap()
        };

        let generic = render(&edit);
        edit.film.negative.negative_stock = stock_number("ultramax-400");
        let full = render(&edit);
        edit.film.negative.stock_strength = 0.5;
        let half = render(&edit);
        edit.film.negative.stock_strength = 0.0;
        assert_same(&render(&edit), &generic, 256, 3, "no stock strength");

        let distance_from_generic = |rgb: &[u8]| -> u32 {
            rgb.iter()
                .zip(&generic)
                .map(|(current, base)| u32::from(current.abs_diff(*base)))
                .sum()
        };
        assert!(distance_from_generic(&half) > 0);
        assert!(distance_from_generic(&half) < distance_from_generic(&full));
        edit.film.negative.stock_strength = 1.0;
        assert_same(&render(&edit), &full, 256, 3, "full stock strength");
        edit.film.negative.stock_strength = 2.0;
        let double = render(&edit);
        assert!(distance_from_generic(&double) > distance_from_generic(&full));
    }
}

#[test]
fn negative_preserves_grain_across_bands_and_viewport_crops() {
    {
        let film = metal();
        let [width, height] = [3809, 113];
        let source = pixels(width, height, 0);
        let mut full = film
            .upload([width, height], [0, 0], width * 4, &source)
            .unwrap();
        let full_scan = scan(&film, &mut full, [width, height]);
        assert_ne!(full_scan, source);
        let crop_size = [203, 103];
        let origin = [1801, 5];
        let portrait = pixels(crop_size[0], crop_size[1], origin[0]);
        let mut crop = film
            .upload(crop_size, origin, crop_size[0] * 4, &portrait)
            .unwrap();
        let crop_scan = scan(&film, &mut crop, [width, height]);
        for y in 4..crop_size[1] - 4 {
            let full_index = ((y + origin[1]) * width + origin[0] + 4) as usize * 4;
            let crop_index = (y * crop_size[0] + 4) as usize * 4;
            let length = (crop_size[0] as usize - 8) * 4;
            assert_same(
                &crop_scan[crop_index..crop_index + length],
                &full_scan[full_index..full_index + length],
                width,
                4,
                &format!("row {y} of the crop, from its column 4"),
            );
        }

        let mut flat_field: Vec<u8> = Vec::new();
        for row in full_scan.chunks_exact(width as usize * 4) {
            flat_field.extend(row[..1500 * 4].chunks_exact(4).flat_map(|rgba| &rgba[..3]));
        }
        let count = flat_field.len() as f64;
        let mean = flat_field.iter().map(|&v| f64::from(v)).sum::<f64>() / count;
        let rms = (flat_field
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / count)
            .sqrt();
        eprintln!("WGSL flat-field mean={mean:.4} RMS={rms:.4}");
        // Values from the same fixture and seed in the retired Metal reference renderer.
        assert!((mean - 128.1918).abs() < 0.2);
        assert!((rms / 4.9680 - 1.0).abs() < 0.05);

        let green: Vec<_> = flat_field
            .chunks_exact(3)
            .map(|rgb| f64::from(rgb[1]))
            .collect();
        let green_mean = green.iter().sum::<f64>() / green.len() as f64;
        let [cross, left_var, right_var] = green
            .chunks_exact(1500)
            .flat_map(|row| row.windows(2))
            .fold([0.0; 3], |[cross, left, right], pair| {
                let a = pair[0] - green_mean;
                let b = pair[1] - green_mean;
                [cross + a * b, left + a * a, right + b * b]
            });
        let correlation = cross / (left_var * right_var).sqrt();
        assert!((correlation - 0.2442).abs() < 0.025);

        let mut contrast: Vec<_> = full_scan
            .chunks_exact(width as usize * 4)
            .map(|row| {
                let sum_rgb = |x: usize| {
                    row[x * 4..x * 4 + 3]
                        .iter()
                        .map(|&v| f64::from(v))
                        .sum::<f64>()
                };
                (sum_rgb(1902) + sum_rgb(1903)) / 6.0 - sum_rgb(1904) / 3.0
            })
            .collect();
        contrast.sort_by(f64::total_cmp);
        assert!((contrast[contrast.len() / 2] - 14.0).abs() < 1.5);

        // Check that the same surface shader draws the grain and the original at 1:1.
        let mut photo = Photo {
            size: [width, height],
            seed: SEED,
            fit: full,
            detail: Some(crop),
            lens_light: Memo::default(),
        };
        let presenter = Presenter::new(&film.gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let extent = wgpu::Extent3d {
            width: 23,
            height: 19,
            depth_or_array_layers: 1,
        };
        let target = film.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview test target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let target_view = target.create_view(&Default::default());
        let mut show = |encoder: &mut wgpu::CommandEncoder, view: &View| {
            let edit = Edit::default();
            let shown = presenter.prepare(&film, encoder, Some(&mut photo), &edit, view, false);
            presenter.draw(
                encoder,
                &target_view,
                shown.unwrap().bindings.as_ref(),
                None,
            );
        };
        let [x, y] = [1891, 41];
        let mut frame = View {
            viewport: [extent.width, extent.height],
            compare: false,
            center: [x as f32 + 11.5, y as f32 + 9.5],
            scale: 1.0,
            warp: None,
        };
        for expected in [&full_scan, &source] {
            let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
            show(&mut encoder, &frame);
            let actual = read(&film, encoder, &target, extent);
            for row in 0..extent.height {
                let offset = 4 * ((y + row) * width + x) as usize;
                let length = 4 * extent.width as usize;
                let start = row as usize * length;
                assert_same(
                    &actual[start..start + length],
                    &expected[offset..offset + length],
                    extent.width,
                    4,
                    &format!("row {row} on the screen"),
                );
            }
            frame.compare = true;
        }

        // The crop editor mirrors the cached Fit image in the presentation pass.
        frame.center[0] = width as f32 - frame.center[0];
        frame.warp = Some([-1.0, 0.0, width as f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        frame.compare = false;
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        show(&mut encoder, &frame);
        let actual = read(&film, encoder, &target, extent);
        for row in 0..extent.height {
            for column in 0..extent.width {
                let source_column = x + extent.width - 1 - column;
                let offset = 4 * ((y + row) * width + source_column) as usize;
                let start = 4 * (row * extent.width + column) as usize;
                assert_eq!(&actual[start..start + 4], &full_scan[offset..offset + 4]);
            }
        }
    }
}

fn pixels(width: u32, height: u32, origin_x: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|_| {
            (origin_x..origin_x + width).flat_map(|x| {
                let value = if x == 1904 { 110 } else { 128 };
                [value, value, value, 255]
            })
        })
        .collect()
}

fn scan(film: &Pipeline, image: &mut Image, size: [u32; 2]) -> Vec<u8> {
    let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
    film.encode(&mut encoder, image, &Edit::default(), size, SEED, None)
        .unwrap();
    read(film, encoder, &image.output, image.extent)
}

fn read(
    film: &Pipeline,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    extent: wgpu::Extent3d,
) -> Vec<u8> {
    let row_bytes = extent.width * 4;
    let stride = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = film.gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("GPU test readback"),
        size: u64::from(stride) * u64::from(extent.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    let submission = film.gpu.queue.submit([encoder.finish()]).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
    film.gpu
        .device
        .poll(crate::gpu::wait_for(submission))
        .unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| &row[..row_bytes as usize])
        .copied()
        .collect()
}

#[test]
fn write_measurement_renders() {
    let Some(directory) = std::env::var_os("GRAINLEGIT_MEASUREMENTS") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    const WIDTH: u32 = 768;
    const HEIGHT: u32 = 512;
    let levels = [16, 40, 64, 100, 128, 161, 204, 240];
    let colours = [
        [165, 112, 98],
        [202, 68, 60],
        [85, 120, 190],
        [74, 145, 91],
        [196, 168, 71],
        [88, 165, 171],
        [186, 191, 178],
        [136, 115, 101],
    ];
    let mut rgba = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let patch = x as usize / 96;
            let sample = match y {
                0..=115 => [levels[patch]; 3],
                128..=245 => [(x * 255 / (WIDTH - 1)) as u8; 3],
                264..=379 => {
                    let level = 90.0 + (0.5 + (x as f32 - 384.0) / 6.0).clamp(0.0, 1.0) * 100.0;
                    [level.round() as u8; 3]
                }
                400..=511 => colours[patch],
                _ => [29; 3],
            };
            rgba.extend([sample[0], sample[1], sample[2], 255]);
        }
    }
    {
        let film = metal();
        let mut image = film
            .upload([WIDTH, HEIGHT], [0, 0], WIDTH * 4, &rgba)
            .unwrap();
        let clean = Edit {
            film: Settings {
                clouds: Clouds {
                    grain: 0.0,
                    ..Clouds::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut scenarios = vec![("source", clean)];
        let changes: &[(&str, fn(&mut Edit))] = &[
            ("exposure-minus", |e| e.adjust.light[0] = -1.0),
            ("exposure-plus", |e| e.adjust.light[0] = 1.0),
            ("brightness", |e| e.adjust.light[1] = 0.8),
            ("highlights", |e| e.adjust.light[2] = 0.8),
            ("shadows", |e| e.adjust.light[3] = 0.8),
            ("contrast", |e| e.adjust.tones[0] = 0.8),
            ("whites", |e| e.adjust.tones[1] = 0.8),
            ("blacks", |e| e.adjust.tones[2] = 0.8),
            ("sharpen", |e| e.adjust.tones[3] = 1.8),
            ("curve", |e| e.adjust.curves[2][0] = 0.67),
            ("red-curve", |e| e.adjust.curves[2][1] = 0.67),
            ("temperature", |e| e.adjust.colour[0] = 0.8),
            ("tint", |e| e.adjust.colour[1] = 0.8),
            ("saturation", |e| e.adjust.colour[2] = 0.8),
            ("vibrance", |e| e.adjust.colour[3] = 0.8),
            ("white-balance", |e| {
                e.adjust.balance = [0.8, 1.08, 1.28, 1.0]
            }),
            ("grain-low", |e| {
                e.film.clouds.grain = 0.45;
                e.film.scan.grain_colour = 0.25;
            }),
            ("grain-default", |e| {
                e.film.clouds.grain = 1.0;
                e.film.scan.grain_colour = 0.25;
            }),
            ("grain-high", |e| {
                e.film.clouds.grain = 2.4;
                e.film.scan.grain_colour = 0.25;
            }),
            ("film-35", |e| {
                e.film.clouds.grain = 1.0;
                e.film.scan.grain_colour = 0.25;
            }),
            ("film-120", |e| {
                e.film.clouds.grain = 1.0;
                e.film.scan.grain_colour = 0.25;
                e.film.negative.negative_width = 56.0;
            }),
            ("portra", |e| e.film.negative.negative_stock = 1),
            ("camera-plus", |e| {
                e.film.negative.negative_stock = 1;
                e.film.negative.exposure = 1.0;
            }),
            ("paper", |e| e.film.print.paper = place("cinema")),
            ("scan-aperture", |e| e.film.scan.scan_aperture = 5.0),
        ];
        for &(name, change) in changes {
            let mut edit = clean;
            change(&mut edit);
            scenarios.push((name, edit));
        }
        for (name, edit) in scenarios {
            // Model an interior viewport of a 6000 px long source at 100%.
            let rgb = film
                .read_rgb(
                    &mut image,
                    &edit,
                    [6000, HEIGHT],
                    SEED,
                    [0, 0, WIDTH, HEIGHT],
                    None,
                )
                .unwrap();
            std::fs::write(directory.join(format!("{name}.rgb")), rgb).unwrap();
        }
    }
}

#[test]
fn grain_strength_and_tone_scale_grain_and_keep_the_mean() {
    {
        let film = metal();
        let [width, height] = [512, 128];
        // Left half dark grey, right half light grey.
        let source: Vec<u8> = (0..height)
            .flat_map(|_| {
                (0..width).flat_map(|x| {
                    let v = if x < width / 2 { 60 } else { 200 };
                    [v, v, v, 255]
                })
            })
            .collect();
        let mut image = film
            .upload([width, height], [0, 0], width * 4, &source)
            .unwrap();
        let mut stats = |strength: f64, tone: f64| {
            let edit = Edit {
                film: Settings {
                    scan: Scan {
                        grain_colour: 0.25,
                        grain_strength: strength,
                        grain_tone: tone,
                        ..Scan::default()
                    },
                    clouds: Clouds {
                        grain_size: 4.0,
                        ..Clouds::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            };
            let rgb = film
                .read_rgb(
                    &mut image,
                    &edit,
                    [6000, height],
                    SEED,
                    [0, 0, width, height],
                    None,
                )
                .unwrap();
            let half = |range: std::ops::Range<u32>| {
                let values: Vec<f64> = (8..height - 8)
                    .flat_map(|y| range.clone().map(move |x| (y * width + x) as usize * 3 + 1))
                    .map(|i| f64::from(rgb[i]))
                    .collect();
                let mean = values.iter().sum::<f64>() / values.len() as f64;
                let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                    / values.len() as f64)
                    .sqrt();
                [mean, sd]
            };
            [half(8..width / 2 - 8), half(width / 2 + 8..width - 8)]
        };
        let [dark, light] = stats(1.0, 0.0);
        let [weak_dark, weak_light] = stats(0.5, 0.0);
        let [tone_dark, tone_light] = stats(1.0, 1.0);
        eprintln!(
            "base {dark:?} {light:?} half {weak_dark:?} {weak_light:?} highlights {tone_dark:?} {tone_light:?}"
        );
        for (a, b) in [
            (dark, weak_dark),
            (light, weak_light),
            (dark, tone_dark),
            (light, tone_light),
        ] {
            assert!((a[0] - b[0]).abs() < 1.5, "mean moved: {a:?} vs {b:?}");
        }
        assert!((weak_dark[1] / dark[1] - 0.5).abs() < 0.1);
        assert!((weak_light[1] / light[1] - 0.5).abs() < 0.1);
        // Towards highlights: the light half gains grain relative to the dark half.
        assert!(tone_light[1] / light[1] > 1.2 * tone_dark[1] / dark[1]);
    }
}

#[test]
fn lens_stops_down_and_uses_one_full_frame_light_map_for_tiles() {
    {
        use crate::edit::Lens;

        let film = metal();
        let size = [832, 576];
        let [width, height] = size;
        let source = |[left, top]: [u32; 2], [w, h]: [u32; 2]| -> Vec<u8> {
            (top..top + h)
                .flat_map(|y| {
                    (left..left + w).flat_map(move |x| {
                        if (285..309).contains(&x) && (240..258).contains(&y) {
                            return [255, 60, 20, 255];
                        }
                        let grey = if (180..194).contains(&x) && (126..140).contains(&y) {
                            255
                        } else if (405..411).contains(&x) && (284..291).contains(&y) {
                            0
                        } else if x >= 660 && y >= 440 && (x / 2 + y / 2) % 2 == 0 {
                            192
                        } else {
                            72
                        };
                        [grey, grey, grey, 255]
                    })
                })
                .collect()
        };
        let mut full = film
            .upload(size, [0, 0], width * 4, &source([0, 0], size))
            .unwrap();
        let clean = Edit {
            film: Settings {
                clouds: Clouds {
                    grain: 0.0,
                    ..Clouds::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        let light = film.prepare_lens_light(&mut encoder, &full, &clean.adjust);
        film.gpu.queue.submit([encoder.finish()]);
        let rect = [0, 0, width, height];
        let mut render = |lens| {
            film.read_rgb(
                &mut full,
                &Edit { lens, ..clean },
                size,
                SEED,
                rect,
                Some(&light),
            )
            .unwrap()
        };
        let pixel = |rgb: &[u8], x, y| {
            let i = ((y * width + x) * 3) as usize;
            [rgb[i], rgb[i + 1], rgb[i + 2]]
        };

        let vignette = Lens {
            vignette: -2.3,
            ..Default::default()
        };
        for (aperture, expected) in [(1.4, 29u8), (2.8, 48), (5.6, 72)] {
            let frame = render(Lens {
                aperture,
                ..vignette
            });
            assert_eq!(pixel(&frame, width / 2, height / 2), [72; 3]);
            assert!(pixel(&frame, 0, 0)[0].abs_diff(expected) <= 2);
        }

        let lens = Lens {
            aperture: 1.4,
            glow: 0.3,
            softness: 0.35,
            ..Default::default()
        };
        let open = render(lens);
        let stopped = render(Lens {
            aperture: 5.6,
            glow: 0.0,
            ..lens
        });
        let neutral = render(Lens::default());
        assert_eq!(stopped, neutral);
        assert!(
            pixel(&open, 197, 133)[0] > 77,
            "glow should spill outside the lamp"
        );
        assert!(pixel(&open, 814, 554)[0] < 185, "the corners should soften");
        assert_eq!(pixel(&open, width / 2, height / 2), [72; 3]);

        let glow_only = |glow| Lens {
            glow,
            ..Default::default()
        };
        let subtle = render(glow_only(0.3));
        let strong = render(glow_only(1.0));
        let [red, green, blue] = pixel(&strong, 315, 249);
        assert_eq!(pixel(&neutral, 315, 249), [72; 3]);
        assert!(red > pixel(&subtle, 315, 249)[0] && pixel(&subtle, 315, 249)[0] > 82);
        assert!(red > green + 25 && green.abs_diff(blue) <= 5);
        assert_eq!(pixel(&strong, 360, 249), [72; 3]);

        let edit = Edit {
            lens: Lens {
                haze: 0.03,
                warmth: 0.12,
                saturation: -0.15,
                ..lens
            },
            ..clean
        };
        let expected = film
            .read_rgb(&mut full, &edit, size, SEED, rect, Some(&light))
            .unwrap();
        let closed = Edit {
            lens: Lens {
                aperture: 5.6,
                glow: 0.0,
                ..edit.lens
            },
            ..edit
        };
        assert_eq!(
            neutral,
            film.read_rgb(&mut full, &closed, size, SEED, rect, None)
                .unwrap()
        );
        assert_eq!(pixel(&expected, 407, 287), [10; 3]);
        let centre = pixel(&expected, width / 2, height / 2);
        assert!(centre[0] > centre[2]);
        let resized_film = Edit {
            film: Settings {
                negative: Negative {
                    negative_width: 56.0,
                    ..edit.film.negative
                },
                ..edit.film
            },
            ..edit
        };
        assert_eq!(
            expected,
            film.read_rgb(&mut full, &resized_film, size, SEED, rect, Some(&light))
                .unwrap()
        );

        let edit = Edit {
            adjust: crate::edit::Adjust {
                tones: [0.0, 0.0, 0.0, 0.5],
                ..edit.adjust
            },
            film: Settings {
                clouds: Clouds {
                    grain: 0.4,
                    ..edit.film.clouds
                },
                scan: Scan {
                    grain_colour: 0.25,
                    ..edit.film.scan
                },
                ..edit.film
            },
            ..edit
        };
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        let light = film.prepare_lens_light(&mut encoder, &full, &edit.adjust);
        film.gpu.queue.submit([encoder.finish()]);
        let expected = film
            .read_rgb(&mut full, &edit, size, SEED, rect, Some(&light))
            .unwrap();
        let origin = [540, 310];
        let tile_size = [270, 250];
        let mut tile = film
            .upload(
                tile_size,
                origin,
                tile_size[0] * 4,
                &source(origin, tile_size),
            )
            .unwrap();
        let pad = edit.padding(size).unwrap();
        let inner = [pad, pad, tile_size[0] - 2 * pad, tile_size[1] - 2 * pad];
        let tiled = film
            .read_rgb(&mut tile, &edit, size, SEED, inner, Some(&light))
            .unwrap();
        for (y, row) in tiled.chunks_exact((inner[2] * 3) as usize).enumerate() {
            let i = ((origin[1] as usize + y + pad as usize) * width as usize
                + (origin[0] + pad) as usize)
                * 3;
            let what = format!("row {y} of the tile");
            assert_same(row, &expected[i..i + row.len()], inner[2], 3, &what);
        }
    }
}

#[test]
fn source_warp_flips_and_clears_beside_the_photo() {
    {
        let film = metal();
        let rgba = [
            20, 30, 40, 255, 80, 80, 80, 255, 100, 120, 140, 255, 20, 30, 40, 255, 80, 80, 80, 255,
            100, 120, 140, 255,
        ];
        let input = film.gpu.upload_texture([3, 2], 12, &rgba).unwrap();
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        let transform = [-1.0, 0.0, 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let warped = film
            .source
            .warp(&film.gpu, &mut encoder, Some(input), [4, 2], transform)
            .unwrap();
        let rgb = film
            .gpu
            .read_rgb_texture(encoder, &warped, [0, 0, 4, 2])
            .unwrap();
        let expected = [100, 120, 140, 80, 80, 80, 20, 30, 40, 0, 0, 0];
        for row in rgb.chunks_exact(expected.len()) {
            assert!(
                row.iter()
                    .zip(expected)
                    .all(|(&got, want)| got.abs_diff(want) <= 1),
                "{row:?}"
            );
        }
    }
}

#[test]
fn live_preview_matches_exact_grain() {
    {
        let film = metal();
        // Eight flat tones, wide enough to measure mean and grain in each.
        let size = [512, 256];
        let rgba: Vec<_> = (0..size[0] * size[1])
            .flat_map(|i| {
                let tone = 30 + 25 * (i % size[0] / 64) as u8;
                [tone, tone, tone, 255]
            })
            .collect();
        let whole = [0, 0, size[0], size[1]];
        let exact = |edit: &Edit| {
            let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            film.read_rgb(&mut image, edit, size, SEED, whole, None)
                .unwrap()
        };
        let live = |from: &Edit, to: &Edit| {
            let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            image.interactive = true;
            film.read_rgb(&mut image, from, size, SEED, whole, None)
                .unwrap();
            // Another live frame first: approximations must not build on each other.
            let mut passing = *from;
            passing.adjust.light[0] = 0.3;
            for edit in [&passing, to] {
                let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
                assert!(
                    film.encode_live(&mut encoder, &mut image, edit, size, SEED, None)
                        .unwrap()
                );
                film.gpu.queue.submit([encoder.finish()]);
            }
            let encoder = film.gpu.device.create_command_encoder(&Default::default());
            film.gpu
                .read_rgb_texture(encoder, &image.output, whole)
                .unwrap()
        };
        // Mean and RMS grain of a tone, away from its edges.
        let measure = |rgb: &[u8], tone: usize| {
            let values: Vec<_> = (0..size[1] as usize)
                .flat_map(|y| (8..56).map(move |x| (y * size[0] as usize + tone * 64 + x) * 3 + 1))
                .map(|index| f64::from(rgb[index]))
                .collect();
            let count = values.len() as f64;
            let mean = values.iter().sum::<f64>() / count;
            let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count;
            (mean, variance.sqrt())
        };

        for (stock, colour) in [
            ("generic", 1.0),
            ("generic", 0.4),
            ("portra-400", 0.4),
            ("vision3-500t", 0.25),
            ("tri-x-400", 0.0),
        ] {
            let mut start = Edit::default();
            start.film.negative.negative_stock = stock_number(stock);
            start.film.scan.grain_colour = colour;
            start.film.clouds.grain_size = 6.0; // Strong grain, so errors in it stand out.

            let same = live(&start, &start);
            let expected = exact(&start);
            let worst = same.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b));
            assert!(worst.max().unwrap() <= 1, "{stock} {colour}: jumps at rest");

            let change = |apply: fn(&mut Edit)| {
                let mut edit = start;
                apply(&mut edit);
                edit
            };
            for (name, edit) in [
                ("brighter", change(|e| e.adjust.light[0] = 1.0)),
                ("darker", change(|e| e.adjust.light[0] = -1.0)),
                ("contrast", change(|e| e.adjust.tones[0] = 0.5)),
                ("film exposure", change(|e| e.film.negative.exposure = 1.0)),
                ("development", change(|e| e.film.negative.development = 1.0)),
                (
                    "vignette",
                    change(|e| {
                        e.lens.aperture = 1.4;
                        e.lens.vignette = -1.0;
                    }),
                ),
                ("grain colour", change(|e| e.film.scan.grain_colour = 0.1)),
                (
                    "grain strength",
                    change(|e| e.film.scan.grain_strength = 1.5),
                ),
                ("paper", change(|e| e.film.print.paper = place("cinema"))),
                (
                    "small print",
                    change(|e| {
                        e.film.print.paper = place("platinum");
                        // Pixels as fine as those of a large photo, so that light spreads.
                        e.film.print.paper_size = 20.0;
                        e.film.print.paper_gloss = -0.5;
                    }),
                ),
                (
                    "print controls",
                    change(|e| {
                        e.film.print.paper = place("matte");
                        e.film.print.paper_strength = 1.5;
                        e.film.print.paper_contrast = 0.5;
                        e.film.print.paper_brightness = -0.3;
                        e.film.print.paper_tone = 1.0;
                    }),
                ),
                (
                    "silver",
                    change(|e| {
                        e.film.print.paper = place("cinema");
                        e.film.print.paper_silver = 1.0;
                    }),
                ),
                ("fibre", change(|e| e.film.print.paper = place("fibre"))),
            ] {
                let approximate = live(&start, &edit);
                let expected = exact(&edit);
                for tone in 0..8 {
                    let (mean, grain) = measure(&approximate, tone);
                    let (exact_mean, exact_grain) = measure(&expected, tone);
                    eprintln!(
                        "{stock} {colour} {name} {tone}: mean {mean:.1}/{exact_mean:.1} grain {grain:.2}/{exact_grain:.2}"
                    );
                    assert!(
                        (mean - exact_mean).abs() < 1.0,
                        "{stock} {name} {tone} mean"
                    );
                    assert!(
                        (grain - exact_grain).abs() < 0.1 + 0.08 * exact_grain,
                        "{stock} {name} {tone} grain"
                    );
                }
            }
        }

        // New clouds come from a half-size draft, whose grain only has to look alike.
        let drafts = [(1.0, 2.0), (1.0, 5.0), (2.5, 3.0), (1.0, 12.0)];
        for (grain, grain_size) in drafts {
            let mut edit = Edit::default();
            edit.film.clouds.grain = grain;
            edit.film.clouds.grain_size = grain_size;
            let start = Edit::default();
            let approximate = live(&start, &edit);
            let expected = exact(&edit);
            for tone in 0..8 {
                let (mean, grain_rms) = measure(&approximate, tone);
                let (exact_mean, exact_rms) = measure(&expected, tone);
                eprintln!(
                    "draft {grain} {grain_size} {tone}: mean {mean:.1}/{exact_mean:.1} grain {grain_rms:.2}/{exact_rms:.2}"
                );
                assert!(
                    (mean - exact_mean).abs() < 1.5,
                    "draft {grain_size} {tone} mean"
                );
                assert!(
                    (grain_rms - exact_rms).abs() < 0.2 + 0.25 * exact_rms,
                    "draft {grain_size} {tone} grain"
                );
            }
        }
    }
}

#[test]
fn prints_match_across_tiles() {
    let film = metal();
    let size = [600, 400];
    let photo = |x: u32, y: u32| {
        let edge = if (x / 50 + y / 40) % 2 == 0 { 30 } else { 220 };
        [edge, (x * 255 / 599) as u8, (y * 255 / 399) as u8]
    };
    for (paper, length) in [
        ("cinema", 254.0),
        ("matte", 25.0),
        ("fibre", 25.0),
        ("platinum", 25.0),
        ("cotton", 25.0),
        ("linen", 25.0),
        ("wool", 25.0),
        ("wool", 254.0),
    ] {
        let mut edit = filmed("portra-400");
        edit.film.print.paper = place(paper);
        edit.film.print.paper_size = length;
        edit.film.print.paper_texture = 2.0;
        edit.film.print.paper_grain = 2.0;
        // Ink that runs far, and long fibres.
        edit.film.print.making.bleed = 3.0;
        edit.film.print.making.length = 2.0;
        edit.film.print.making.stretch = 3.0;
        let mut full = film.upload(size, [0, 0], 2400, &flat(size, photo)).unwrap();
        let whole = [0, 0, 600, 400];
        let expected = film
            .read_rgb(&mut full, &edit, size, SEED, whole, None)
            .unwrap();
        let padding = edit.padding(size).unwrap();
        let [x, y, width, height] = [200, 120, 230, 160];
        let [left, top] = [x - padding, y - padding];
        let outer = [width + 2 * padding, height + 2 * padding];
        let source = flat(outer, |x, y| photo(left + x, top + y));
        let mut tile = film
            .upload(outer, [left, top], outer[0] * 4, &source)
            .unwrap();
        let region = [padding, padding, width, height];
        let actual = film
            .read_rgb(&mut tile, &edit, size, SEED, region, None)
            .unwrap();
        let worst = (0..height)
            .flat_map(|row| {
                let start = (((y + row) * size[0] + x) * 3) as usize;
                let expected = &expected[start..start + width as usize * 3];
                let actual = &actual[(row * width * 3) as usize..];
                expected.iter().zip(actual).map(|(a, b)| a.abs_diff(*b))
            })
            .max();
        assert!(worst.unwrap() <= 1, "paper {paper} differs by {worst:?}");
    }
}

#[test]
fn a_print_shows_its_paper() {
    let film = metal();
    let size = [256, 256];
    let render = |tone: u8, change: &dyn Fn(&mut Settings)| {
        let mut edit = filmed("generic");
        edit.film.clouds.grain = 0.0001;
        edit.film.print.paper = place("cinema");
        change(&mut edit.film);
        let mut image = film
            .upload(size, [0, 0], 1024, &flat(size, |_, _| [tone; 3]))
            .unwrap();
        let rgb = film
            .read_rgb(&mut image, &edit, size, SEED, [0, 0, 256, 256], None)
            .unwrap();
        statistics(&rgb)
    };
    let smooth = |film: &mut Settings| {
        film.print.paper_texture = 0.0;
        film.print.paper_grain = 0.0;
    };
    let (_, clean) = render(118, &smooth);
    assert!(clean < 0.6, "{clean}");
    // Of a small part of the print, as large as in an export.
    let (_, grain) = render(118, &|film| {
        smooth(film);
        film.print.paper_grain = 4.0;
        film.print.paper_size = 10.0;
    });
    assert!(grain > 1.0, "{grain}");
    let (_, relief) = render(0, &|film| {
        smooth(film);
        film.print.paper_texture = 2.0;
        film.print.paper_size = 20.0;
    });
    assert!(relief > 1.0, "{relief}");
    let [gloss, matte] = [1.0, -1.0].map(|gloss| {
        render(0, &|film| {
            smooth(film);
            film.print.paper_gloss = gloss;
        })
        .0[1]
    });
    assert!(gloss + 10.0 < matte, "{gloss} {matte}");
    // At no strength, the print is the scan.
    let [scan, faint] = [0.0, 0.001].map(|strength| {
        render(118, &|film| {
            smooth(film);
            film.print.paper_strength = strength;
        })
        .0
    });
    for c in 0..3 {
        assert!((scan[c] - faint[c]).abs() < 1.0, "{scan:?} {faint:?}");
    }
}

/// Sheets as the print has them, against sheets on which every fibre can be seen: made with pixels
/// of 4 µm, which are then averaged. So this holds the shortcuts of mill.rs, which gives each fibre
/// and bump the mean over a pixel before the press, and works out what the pixels can't show.
fn looks_the_same_from_afar(id: &str) {
    looks_the_same_when_made(id, Making::default());
}

fn looks_the_same_when_made(id: &str, making: Making) {
    const FINE: f64 = 0.004;
    const SIDE: u32 = 1536;
    let film = metal();
    let printer = Printer::new(&film.gpu);
    let make = |paper: &Paper, pitch: f64, side: u32| {
        let settings = Settings {
            print: Printing {
                paper_coating: 3.0,
                making,
                ..Printing::default()
            },
            ..Settings::default()
        };
        let sheet = mill::sheet(
            paper.make,
            pitch,
            paper.scatter,
            !paper.coated,
            &settings.print,
        );
        let gpu = &film.gpu;
        // Rows of a copy are a multiple of 256 bytes.
        let wide = side.next_multiple_of(32);
        let extent = gpu.image_extent([wide, side]).unwrap();
        let usage = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let texture = gpu.texture(extent, LINEAR, "sheet", usage);
        let view = texture.create_view(&Default::default());
        let size = u64::from(wide * side) * 8;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        printer.make_sheet(
            gpu,
            &mut encoder,
            extent,
            &sheet.recipe,
            &printer.still(gpu),
            &view,
        );
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wide * 8),
                    rows_per_image: None,
                },
            },
            extent,
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        gpu.device.poll(wait_for(submission.unwrap())).unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap();
        let halves: &[u16] = bytemuck::cast_slice(&bytes);
        let pixels: Vec<[f64; 4]> = halves
            .chunks_exact(4 * wide as usize)
            .flat_map(|row| row.chunks_exact(4).take(side as usize))
            .map(|texel| std::array::from_fn(|c| from_half(texel[c])))
            .collect();
        (sheet, pixels)
    };
    let square = |pixels: &[[f64; 4]], c: usize, mean: f64| {
        pixels.iter().map(|p| (p[c] - mean).powi(2)).sum::<f64>() / pixels.len() as f64
    };
    let paper = PAPERS.iter().find(|paper| paper.id == id).unwrap();
    {
        let (fine, all) = make(paper, FINE, SIDE);
        // Threads rise more steeply to their sides than along them.
        let square = |pixels: &[[f64; 4]], c: usize, mean: f64| match c {
            0 => 0.5 * (square(pixels, 0, mean) + square(pixels, 1, mean)),
            _ => square(pixels, c, mean),
        };
        let whole = square(&all, 0, 0.0).sqrt();
        let dyed = square(&all, 3, 1.0).sqrt();
        for step in [4, 8, 16, 24, 48] {
            let side = SIDE / step;
            let averaged: Vec<[f64; 4]> = (0..side * side)
                .map(|i| {
                    let [x, y] = [i % side * step, i / side * step];
                    let mut sum = [0.0; 4];
                    for at in 0..step * step {
                        let pixel = all[((y + at / step) * SIDE + x + at % step) as usize];
                        sum = std::array::from_fn(|c| sum[c] + pixel[c]);
                    }
                    sum.map(|sum| sum / f64::from(step * step))
                })
                .collect();
            let (sheet, live) = make(paper, FINE * f64::from(step), side);
            // The slope along x, and the coating.
            for c in [0, 3] {
                let mean = f64::from(u8::from(c == 3));
                let [ours, theirs] = [&live, &averaged].map(|p| square(p, c, mean).sqrt());
                // A coating without a pattern, or pixels wider than a bump, which show little.
                if theirs < 1e-6 || theirs < [0.4 * whole, 0.0, 0.0, 0.7 * dyed][c] {
                    continue;
                }
                let both = live.iter().zip(&averaged);
                let product: f64 = both
                    .map(|(a, b)| match c {
                        0 => 0.5 * (a[0] * b[0] + a[1] * b[1]),
                        _ => (a[c] - mean) * (b[c] - mean),
                    })
                    .sum();
                let alike = product / live.len() as f64 / ours / theirs;
                let told = if c == 0 {
                    sheet.shown.sqrt()
                } else if sheet.uneven > 0.0 {
                    sheet.uneven * std::f64::consts::LN_10
                } else {
                    // Only prints of iron need to know.
                    ours
                };
                eprintln!(
                    "{} {step} {c}: {ours:.4}, not {theirs:.4}, told {told:.4}, alike {alike:.3}",
                    paper.id
                );
                assert!(
                    (ours / theirs - 1.0).abs() < 0.2 && (told / theirs - 1.0).abs() < 0.3,
                    "{} {step} {c}: {ours} {theirs} {told}",
                    paper.id
                );
                assert!(alike > 0.9, "{} {step} {c}: {alike}", paper.id);
            }
        }
        // Moire is a wave that is wider than the pixels, and that the sheet itself does not have.
        let threads = matches!(paper.make, Make::Cloth(_));
        for step in [36, 44, 50, 52, 54, 60, 72] {
            if !threads {
                break;
            }
            const BLOCK: u32 = 4;
            let side = SIDE / step / BLOCK * BLOCK;
            let live = make(paper, FINE * f64::from(step), side).1;
            let coarse = |pixels: &[[f64; 4]], width: u32, block: u32| -> Vec<[f64; 4]> {
                let blocks = side / BLOCK;
                (0..blocks * blocks)
                    .map(|i| {
                        let [x, y] = [i % blocks * block, i / blocks * block];
                        let mut sum = [0.0; 4];
                        for at in 0..block * block {
                            let place = (y + at / block) * width + x + at % block;
                            sum = std::array::from_fn(|c| sum[c] + pixels[place as usize][c]);
                        }
                        sum.map(|sum| sum / f64::from(block * block))
                    })
                    .collect()
            };
            let ours = coarse(&live, side, BLOCK);
            let theirs = coarse(&all, SIDE, BLOCK * step);
            let apart: Vec<[f64; 4]> = ours
                .iter()
                .zip(&theirs)
                .map(|(a, b)| std::array::from_fn(|c| a[c] - b[c]))
                .collect();
            let moire = square(&apart, 0, 0.0).sqrt();
            eprintln!(
                "{} {step}: moire {:.3} of the relief",
                paper.id,
                moire / whole
            );
            assert!(moire < 0.08 * whole, "{} {step}: {moire} {whole}", paper.id);
        }
        // All of the slope counts, whether it shows or not.
        assert!(
            (whole / fine.slope.sqrt() - 1.0).abs() < 0.25,
            "{}: {whole} {}",
            paper.id,
            fine.slope.sqrt()
        );
    }
}

#[test]
fn plastic_paper_from_afar() {
    for id in ["cinema", "matte"] {
        looks_the_same_from_afar(id);
    }
}

#[test]
fn fibre_paper_from_afar() {
    for id in ["fibre", "platinum"] {
        looks_the_same_from_afar(id);
    }
}

#[test]
fn paper_made_otherwise_from_afar() {
    let making = Making {
        pattern: 2.0,
        ..Making::default()
    };
    looks_the_same_when_made("cinema", making);
    let making = Making {
        ripples: 2.0,
        ripple: 0.7,
        tooth: 0.0,
        marks: 0.5,
        fibres: 2.0,
        ..Making::default()
    };
    looks_the_same_when_made("fibre", making);
    looks_the_same_when_made("platinum", making);
}

#[test]
fn wool_with_much_curl_has_ringlets() {
    let film = metal();
    let size = [240, 180];
    let rgba = [200, 190, 175, 255].repeat(240 * 180);
    let render = |curl: f64| {
        let mut edit = Edit::default();
        edit.film.clouds.grain = 1e-4;
        edit.film.print.paper = place("wool");
        edit.film.print.making.curl = curl;
        let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
        // As fine as a whole photo on a screen.
        let whole = [0, 0, size[0], size[1]];
        film.read_rgb(&mut image, &edit, [1600, 1200], SEED, whole, None)
            .unwrap()
    };
    let change = |a: &[u8], b: &[u8]| {
        let sum: u64 = a
            .iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        sum as f64 / a.len() as f64
    };
    let usual = render(1.0);
    // Less curl only straightens fibres, which are too fine to see here.
    let [straight, ringed] = [0.0, 2.0].map(|curl| change(&usual, &render(curl)));
    assert!(ringed > 1.5 * straight, "{straight} {ringed}");
}

#[test]
fn cotton_from_afar() {
    for id in ["cotton"] {
        looks_the_same_from_afar(id);
    }
}

#[test]
fn linen_from_afar() {
    for id in ["linen"] {
        looks_the_same_from_afar(id);
    }
}

#[test]
fn wool_from_afar() {
    for id in ["wool"] {
        looks_the_same_from_afar(id);
    }
}

#[test]
fn a_new_print_of_the_same_negative_has_exact_grain() {
    let film = metal();
    let size = [96, 64];
    let rgba = flat(size, |x, y| [(2 * x) as u8, (3 * y) as u8, 120]);
    let whole = [0, 0, size[0], size[1]];
    let mut edit = filmed("portra-400");
    edit.film.clouds.grain = 2.0;
    edit.film.scan.grain_colour = 0.4;
    edit.film.print.paper = place("cinema");
    let upload = || film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
    let mut image = upload();
    image.interactive = true;
    let mut live = |edit: &Edit| {
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        film.encode_live(&mut encoder, &mut image, edit, size, SEED, None)
            .unwrap()
    };
    assert!(live(&edit), "nothing to print again yet");
    film.read_rgb(&mut image, &edit, size, SEED, whole, None)
        .unwrap();

    let mut printed = edit;
    printed.film.print.paper_contrast = 0.5;
    let mut live = |edit: &Edit| {
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        film.encode_live(&mut encoder, &mut image, edit, size, SEED, None)
            .unwrap()
    };
    assert!(!live(&printed), "a print of the same negative is exact");
    let again = film
        .read_rgb(&mut image, &printed, size, SEED, whole, None)
        .unwrap();
    let anew = film
        .read_rgb(&mut upload(), &printed, size, SEED, whole, None)
        .unwrap();
    assert!(again == anew);

    // Everything before the print needs another negative.
    let changes: [fn(&mut Edit); 4] = [
        |edit| edit.film.negative.exposure = 0.5,
        |edit| edit.film.clouds.grain_size = 1.5,
        |edit| edit.film.scan.grain_tone = 0.5,
        |edit| edit.adjust.light[0] = 0.5,
    ];
    for change in changes {
        let mut other = printed;
        change(&mut other);
        film.read_rgb(&mut image, &printed, size, SEED, whole, None)
            .unwrap();
        let kept = film
            .read_rgb(&mut image, &other, size, SEED, whole, None)
            .unwrap();
        let anew = film
            .read_rgb(&mut upload(), &other, size, SEED, whole, None)
            .unwrap();
        assert!(kept == anew && kept != again);
    }
}

/// What layers.rs promises for a new layer: it shows where it is, changes nothing elsewhere, is the
/// same in tiles, and gets the room that it needs.
#[test]
fn a_layer_only_changes_what_it_covers() {
    let film = metal();
    let size = [600, 400];
    let rgba = [150, 130, 110, 255].repeat(600 * 400);
    let render = |edit: &Edit, [x, y, width, height]: [u32; 4]| {
        let rgba = &rgba[..(4 * width * height) as usize];
        let mut image = film
            .upload([width, height], [x, y], 4 * width, rgba)
            .unwrap();
        film.read_rgb(&mut image, edit, size, SEED, [0, 0, width, height], None)
            .unwrap()
    };
    let pitch = 254.0 / 600.0;
    for id in ["cinema", "cotton"] {
        let mut edit = mounted(id, 0, 0.0);
        edit.mount.border = 0.0;
        edit.mount.lit = true;
        edit.film.clouds.grain = 1e-7;
        let whole = [0, 0, size[0], size[1]];
        let plain = render(&edit, whole);
        let mut covered = edit;
        covered.mount.swatch = 40.0;
        let edge = (40.0 / pitch) as usize;
        let shown = render(&covered, whole);
        let mut changed = 0;
        for (i, (before, after)) in plain.chunks(3).zip(shown.chunks(3)).enumerate() {
            let [x, y] = [i % 600, i / 600];
            if x > edge + 1 || y > edge + 1 {
                assert_eq!(before, after, "{id}: something at {x}, {y}");
            } else if after[1] < before[1] {
                changed += 1;
            }
        }
        assert!(changed > 9 * edge * edge / 10, "{id}: {changed} pixels");

        // The part from the middle on, with the same swatch.
        let part = [64, 32, 200, 150];
        let tile = render(&covered, part);
        let same = (0..150).all(|y| {
            // The outer pixels of a tile would come from its neighbour.
            let row = |rgb: &[u8], x: usize, y: usize, wide: usize| {
                rgb[3 * (y * wide + x)..][..3 * 180].to_vec()
            };
            y < 10 || y > 139 || row(&tile, 10, y, 200) == row(&shown, 74, y + 32, 600)
        });
        assert!(same, "{id}: another tile");

        covered.mount.border = 12.0;
        let usual = Edit {
            mount: crate::Mount {
                swatch: 0.0,
                ..covered.mount
            },
            ..covered
        };
        assert_eq!(covered.inset(size), (52.0_f64 / pitch).ceil() as u32);
        assert_eq!(usual.inset(size), (19.0_f64 / pitch).ceil() as u32);
    }
}

#[test]
fn only_cloth_wrinkles() {
    let film = metal();
    let size = [480, 360];
    let rgba = [150, 130, 110, 255].repeat(480 * 360);
    let render = |id: &str, border: f64, wrinkles: f64| {
        let mut edit = mounted(id, 0, 0.0);
        edit.film.print.making.wrinkles = wrinkles;
        edit.mount.border = border;
        let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
        let [width, height] = edit.framed(size);
        film.read_rgb(&mut image, &edit, size, SEED, [0, 0, width, height], None)
            .unwrap()
    };
    for paper in &PAPERS {
        let cloth = matches!(paper.make, Make::Cloth(_));
        for border in [0.0, 12.0] {
            let [usual, more] = [1.0, 3.0].map(|wrinkles| render(paper.id, border, wrinkles));
            assert_eq!(usual != more, cloth, "{}, border {border}", paper.id);
        }
    }
}

/// A print of a grey photo with one dark side, from `edge` on.
fn sided(film: &Pipeline, edit: &Edit, size: [u32; 2], edge: u32) -> ([u32; 2], Vec<u8>) {
    let photo = flat(size, |x, _| if x < edge { [40; 3] } else { [190; 3] });
    let mut image = film.upload(size, [0, 0], size[0] * 4, &photo).unwrap();
    let framed @ [width, height] = edit.framed(size);
    let whole = [0, 0, width, height];
    let rgb = film.read_rgb(&mut image, edit, size, SEED, whole, None);
    (framed, rgb.unwrap())
}

#[test]
fn a_shift_moves_the_picture_with_its_sheet() {
    let film = metal();
    // Half a millimetre to a pixel.
    let size = [508, 300];
    let sides = |push: f64| {
        let mut edit = mounted("gloss", 0, 0.0);
        edit.mount.tears = 0;
        edit.mount.push = push;
        let ([width, height], rgb) = sided(&film, &edit, size, 200);
        let row = |x: u32| f64::from(rgb[((height / 2 * width + x) * 3 + 1) as usize]);
        // The left side of the sheet, of the picture, and of its bright part.
        let after = |first: u32, bright: bool| {
            let found = (first..width).find(|&x| (row(x) > 100.0) == bright);
            f64::from(found.unwrap())
        };
        let picture = after(edit.inset(size) - 12, false);
        [picture, after(picture as u32, true)]
    };
    let [still, moved] = [0.0, 3.0].map(sides);
    for (still, moved) in still.into_iter().zip(moved) {
        assert!((still - moved - 6.0).abs() <= 1.0, "{still} {moved}");
    }
}

#[test]
fn wrinkles_and_folds_bend_straight_lines() {
    let film = metal();
    let size = [508, 380];
    // How far the edge in each row is from where the photo has it, in pixels.
    let strays = |id: &str, folds: u32, wrinkles: f64| {
        let mut edit = mounted(id, folds, 0.0);
        edit.mount.tears = 0;
        edit.mount.dust = 0.0;
        edit.film.print.making.wrinkles = wrinkles;
        let ([width, _], rgb) = sided(&film, &edit, size, 200);
        let inset = edit.inset(size);
        let rows = (inset + 20..inset + size[1] - 20).map(|y| {
            let bright = |x: &u32| rgb[((y * width + x) * 3 + 1) as usize] > 110;
            let edge = (inset + 150..inset + 250).find(bright).unwrap();
            (f64::from(edge) - f64::from(inset + 200)).abs()
        });
        let far: Vec<f64> = rows.collect();
        let most = far.iter().copied().fold(0.0, f64::max);
        (most, far.iter().sum::<f64>() / far.len() as f64)
    };
    assert!(strays("gloss", 0, 1.0).0 <= 1.0);
    assert!(strays("cotton", 0, 0.0).0 <= 2.0);
    assert!(strays("gloss", 2, 1.0).0 >= 2.0);
    let [usual, crumpled] = [1.0, 3.0].map(|wrinkles| strays("cotton", 0, wrinkles));
    assert!(
        usual.0 >= 2.0 && crumpled.1 > 1.3 * usual.1,
        "{usual:?} {crumpled:?}"
    );
    // Never further than a tile brings along.
    let mut edit = mounted("cotton", 0, 0.0);
    edit.film.print.making.wrinkles = 3.0;
    assert!(crumpled.0 <= f64::from(edit.moves(size)));
}

#[test]
fn a_print_without_a_border_has_no_gap_at_its_sides() {
    let film = metal();
    let size = [508, 380];
    for (id, folds) in [("cotton", 2), ("wool", 0), ("fibre", 2), ("platinum", 3)] {
        let mut edit = mounted(id, folds, 0.0);
        edit.mount = crate::Mount {
            border: 0.0,
            tears: 0,
            lit: true,
            dust: 0.0,
            handling: 0.0,
            ..edit.mount
        };
        edit.film.print.making.wrinkles = 3.0;
        // All dark, so white paper would show.
        let ([width, height], rgb) = sided(&film, &edit, size, size[0]);
        let side = |x: u32, y: u32| x < 3 || y < 3 || x >= width - 3 || y >= height - 3;
        let pixels = (0..width * height).filter(|at| side(at % width, at / width));
        let most = pixels.map(|at| rgb[at as usize * 3 + 1]).max().unwrap();
        assert!(most < 150, "{id}: {most}");
    }
}

#[test]
fn grain_stays_even_where_a_print_moves() {
    let film = metal();
    let size = [800, 600];
    let grain = |push: f64| {
        let mut edit = filmed("portra-400");
        edit.film.print.paper = place("gloss");
        edit.mount = crate::Mount {
            border: 10.0,
            lit: true,
            dust: 0.0,
            handling: 0.0,
            push,
            ..Default::default()
        };
        let ([width, _], rgb) = sided(&film, &edit, size, 0);
        let inset = edit.inset(size);
        let at =
            |x: u32, y: u32| f64::from(rgb[(((inset + y) * width + inset + x) * 3 + 1) as usize]);
        // Between neighbours, so that the light of the lamp does not count.
        let steps = (200..400).flat_map(|y| (200..500).map(move |x| (x, y)));
        let squares: f64 = steps.map(|(x, y)| (at(x + 1, y) - at(x, y)).powi(2)).sum();
        (squares / 60_000.0).sqrt()
    };
    let pixel = 254.0 / 800.0;
    let whole = grain(3.0 * pixel);
    for part in [3.25, 3.5, 3.75] {
        let share = grain(part * pixel) / whole;
        println!("{part}: {share:.3}");
        assert!((0.75..1.2).contains(&share), "{part}: {share}");
    }
}

/// Run with `--release --nocapture`. How long a print takes, with and without a new sheet.
#[test]
#[ignore = "a measurement"]
fn time_sheets() {
    let film = metal();
    let printer = Printer::new(&film.gpu);
    let extent = film.gpu.image_extent([4000, 3000]).unwrap();
    for paper in &PAPERS {
        let settings = Settings::default();
        let pitch = 254.0 / 4000.0;
        let sheet = mill::sheet(
            paper.make,
            pitch,
            paper.scatter,
            !paper.coated,
            &settings.print,
        );
        let view = film.gpu.linear(extent);
        let mut times: Vec<f64> = (0..12)
            .map(|_| {
                let start = std::time::Instant::now();
                let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
                printer.make_sheet(
                    &film.gpu,
                    &mut encoder,
                    extent,
                    &sheet.recipe,
                    &printer.still(&film.gpu),
                    &view,
                );
                film.gpu.finish(encoder).unwrap();
                let wait = wgpu::PollType::wait_indefinitely();
                film.gpu.device.poll(wait).unwrap();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{}: {:.1} ms for 12 MP", paper.id, times[6]);
    }
    // Whole prints of the same sheet, as while a slider moves.
    let size = [4000, 3000];
    let photo = flat(size, |x, y| [(x / 16) as u8, (y / 12) as u8, 90]);
    let mut image = film.upload(size, [0, 0], 16000, &photo).unwrap();
    for paper in ["linen", "wool"].map(place) {
        let mut edit = filmed("generic");
        edit.film.print.paper = paper;
        let mut times: Vec<f64> = (0..8)
            .map(|step| {
                edit.film.print.paper_strength = 0.9 + 0.01 * f64::from(step);
                let start = std::time::Instant::now();
                let whole = [0, 0, size[0], size[1]];
                film.read_rgb(&mut image, &edit, size, SEED, whole, None)
                    .unwrap();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let id = PAPERS[paper as usize - 1].id;
        println!("whole print on {id}: {:.1} ms", times[3]);
    }
    let start = std::time::Instant::now();
    let rows = crate::darkroom::iron_dyes(&PAPERS[place("platinum") as usize - 1], 5).len();
    println!("{rows} colours of a platinum print: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let rows = crate::enlarger::table().len();
    println!("{rows} spectra: {:?}", start.elapsed());
}

fn from_half(half: u16) -> f64 {
    let sign = if half >> 15 == 1 { -1.0 } else { 1.0 };
    let [exponent, fraction] = [half >> 10 & 31, half & 1023].map(f64::from);
    let whole = if exponent == 0.0 { 0.0 } else { 1.0 };
    sign * (whole + fraction / 1024.0) * (exponent.max(1.0) - 15.0).exp2()
}

fn metal() -> Pipeline {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    Pipeline::new(&adapter, None).unwrap()
}

fn stock_number(id: &str) -> u32 {
    let place = negative_stocks().iter().position(|stock| stock.id == id);
    place.map_or(0, |place| place as u32 + 1)
}

/// A paper, as settings have it.
fn place(id: &str) -> u32 {
    PAPERS.iter().position(|paper| paper.id == id).unwrap() as u32 + 1
}

/// An edit on this film.
fn filmed(stock: &str) -> Edit {
    let mut edit = Edit::default();
    edit.film.negative.negative_stock = stock_number(stock);
    edit
}

fn flat(size: [u32; 2], colour: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    (0..size[0] * size[1])
        .flat_map(|i| {
            let [r, g, b] = colour(i % size[0], i / size[0]);
            [r, g, b, 255]
        })
        .collect()
}

/// Mean of each channel, and the RMS of the green one.
fn statistics(rgb: &[u8]) -> ([f64; 3], f64) {
    let count = (rgb.len() / 3) as f64;
    let mean = std::array::from_fn(|channel| {
        let values = rgb.iter().skip(channel).step_by(3);
        values.map(|&value| f64::from(value)).sum::<f64>() / count
    });
    let green = rgb.iter().skip(1).step_by(3);
    let variance = green.map(|&value| (f64::from(value) - mean[1]).powi(2));
    (mean, (variance.sum::<f64>() / count).sqrt())
}

#[test]
fn black_and_white_film_is_neutral_and_filters_change_its_greys() {
    let film = metal();
    let size = [96, 96];
    let render = |edit: &Edit, colour: [u8; 3]| {
        let source = flat(size, |_, _| colour);
        let mut image = film.upload(size, [0, 0], 384, &source).unwrap();
        let area = [0, 0, size[0], size[1]];
        film.read_rgb(&mut image, edit, size, SEED, area, None)
            .unwrap()
    };
    let [sky, grey] = [[90, 140, 220], [128; 3]];
    for stock in ["tri-x-400", "t-max-400", "t-max-p3200"] {
        for strength in [0.0, 1.0] {
            let mut edit = filmed(stock);
            edit.film.scan.grain_colour = 0.0;
            edit.film.negative.stock_strength = strength;
            let plain = render(&edit, sky);
            for pixel in plain.chunks_exact(3) {
                let spread = pixel.iter().max().unwrap() - pixel.iter().min().unwrap();
                assert!(spread <= 1, "{stock}: {pixel:?}");
            }
            let mean = |rgb: &[u8]| statistics(rgb).0[1];
            let before = [mean(&plain), mean(&render(&edit, grey))];
            edit.film.negative.filter = 3;
            let after = [sky, grey].map(|colour| mean(&render(&edit, colour)));
            assert!(after[0] < before[0] - 20.0, "{stock}: {before:?} {after:?}");
            assert!((after[1] - before[1]).abs() < 1.0, "greys stay as they are");
        }
    }
}

#[test]
fn black_has_neutral_grain_without_a_lift() {
    let film = metal();
    let size = [256, 256];
    let whole = [0, 0, 256, 256];
    for stock in ["generic", "portra-800", "vision3-500t"] {
        for (colour, strength) in [(1.0, 1.0), (0.25, 1.0), (0.25, 2.0)] {
            let mut edit = filmed(stock);
            edit.film.clouds.grain_size = 3.0;
            edit.film.scan.grain_colour = colour;
            edit.film.scan.grain_strength = strength;
            let mut image = film
                .upload(size, [0, 0], 1024, &flat(size, |_, _| [0; 3]))
                .unwrap();
            let rgb = film
                .read_rgb(&mut image, &edit, [6000, 4000], SEED, whole, None)
                .unwrap();
            let (mean, grain) = statistics(&rgb);
            eprintln!("{stock} {colour} {strength}: mean {mean:.2?} grain {grain:.2}");
            assert!(grain > 1.0, "{stock}: no grain in black");
            assert!(
                mean.iter().all(|&mean| mean < 2.5),
                "{stock}: lifted {mean:?}"
            );
            let spread = mean.iter().fold(0.0, |a: f64, &b| a.max(b))
                - mean.iter().fold(255.0, |a: f64, &b| a.min(b));
            assert!(spread < 1.0, "{stock}: tinted {mean:?}");

            edit.film.clouds.grain = 0.0;
            let mut image = film
                .upload(size, [0, 0], 1024, &flat(size, |_, _| [0; 3]))
                .unwrap();
            let clean = film
                .read_rgb(&mut image, &edit, [6000, 4000], SEED, whole, None)
                .unwrap();
            assert!(
                clean.iter().all(|&value| value == 0),
                "{stock}: fog without grain"
            );
        }
    }
}

#[test]
fn film_and_lens_effects_match_across_tiles() {
    let film = metal();
    let size = [600, 400];
    let photo = |x: u32, y: u32| {
        let edge = if (x / 50 + y / 40) % 2 == 0 { 30 } else { 220 };
        [edge, (x * 255 / 599) as u8, (y * 255 / 399) as u8]
    };
    let map = film
        .gpu
        .upload_texture(
            [75, 50],
            300,
            &flat([75, 50], |x, y| [(x * 3 + y) as u8; 3]),
        )
        .unwrap();
    let ratios = [1.0, 1.0, 1.0, 6.0, 6.0, 6.0, 1.0, 1.0, 1.0];
    let gain = |[left, top]: [u32; 2]| {
        let to_map = [
            0.125,
            0.0,
            0.125 * left as f32,
            0.0,
            0.125,
            0.125 * top as f32,
            0.0,
            0.0,
            1.0,
        ];
        Some(GainMap::new(&map, to_map, ratios).unwrap())
    };
    let mut edit = filmed("portra-400");
    edit.adjust.light[0] = -1.0;
    edit.adjust.tones[3] = 1.0;
    edit.film.scan.grain_colour = 0.25;
    edit.film.clouds.grain_size = 2.0;
    edit.film.negative.stock_strength = 2.0;
    // A narrow film makes the inhibitor spread over several pixels.
    edit.film.negative.negative_width = 4.0;
    edit.lens = Lens {
        aperture: 1.4,
        vignette: -2.0,
        glow: 0.4,
        haze: 0.12,
        softness: 1.0,
        warmth: 0.3,
        saturation: -0.3,
    };
    let mut full = film.upload(size, [0, 0], 2400, &flat(size, photo)).unwrap();
    full.gain = gain([0, 0]);
    let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
    let light = film.prepare_lens_light(&mut encoder, &full, &edit.adjust);
    film.gpu.queue.submit([encoder.finish()]);
    let expected = film
        .read_rgb(&mut full, &edit, size, SEED, [0, 0, 600, 400], Some(&light))
        .unwrap();

    let padding = edit.padding(size).unwrap();
    for inside in [[0, 0, 300, 200], [300, 0, 300, 200], [150, 120, 280, 160]] {
        let [x, y, width, height]: [u32; 4] = inside;
        let [left, top] = [x.saturating_sub(padding), y.saturating_sub(padding)];
        let right = (x + width + padding).min(size[0]);
        let bottom = (y + height + padding).min(size[1]);
        let outer = [right - left, bottom - top];
        let source = flat(outer, |x, y| photo(left + x, top + y));
        let mut tile = film
            .upload(outer, [left, top], outer[0] * 4, &source)
            .unwrap();
        tile.gain = gain([left, top]);
        let region = [x - left, y - top, width, height];
        let actual = film
            .read_rgb(&mut tile, &edit, size, SEED, region, Some(&light))
            .unwrap();
        let worst = (0..height)
            .flat_map(|row| {
                let start = (((y + row) * size[0] + x) * 3) as usize;
                let expected = &expected[start..start + width as usize * 3];
                let actual = &actual[(row * width * 3) as usize..];
                expected.iter().zip(actual).map(|(a, b)| a.abs_diff(*b))
            })
            .max();
        assert!(worst.unwrap() <= 1, "tile {inside:?} differs by {worst:?}");
    }
}

#[test]
fn lower_exposure_restores_highlights_from_the_gain_map() {
    let film = metal();
    let size = [64, 16];
    // White everywhere in the photo; the scene is four times brighter on the right.
    let white = flat(size, |_, _| [255; 3]);
    let map = film
        .gpu
        .upload_texture(
            size,
            256,
            &flat(size, |x, _| [if x < 32 { 0 } else { 255 }; 3]),
        )
        .unwrap();
    let to_map = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let ratios = [1.0, 1.0, 1.0, 4.0, 4.0, 4.0, 1.0, 1.0, 1.0];
    for grain in [0.0, 1e-3] {
        let render = |exposure: f32, film_exposure: f64| {
            let mut edit = filmed("generic");
            edit.film.clouds.grain = grain;
            edit.film.negative.exposure = film_exposure;
            edit.adjust.light[0] = exposure;
            let mut image = film.upload(size, [0, 0], 256, &white).unwrap();
            image.gain = Some(GainMap::new(&map, to_map, ratios).unwrap());
            let rgb = film
                .read_rgb(&mut image, &edit, size, SEED, [0, 0, 64, 16], None)
                .unwrap();
            [rgb[(8 * 64 + 8) * 3 + 1], rgb[(8 * 64 + 56) * 3 + 1]]
        };
        assert_eq!(render(0.0, 0.0), [255, 255], "the default keeps the photo");
        let [plain, bright] = render(-1.0, 0.0);
        assert!(plain.abs_diff(188) <= 1 && bright > 245, "{plain} {bright}");
        let [plain, bright] = render(-3.0, 0.0);
        assert!(bright > plain + 50 && bright < 200, "{plain} {bright}");
        let [plain, bright] = render(0.0, -1.0);
        assert!(bright > plain + 50, "film exposure: {plain} {bright}");
    }
}

#[test]
fn light_above_white_survives_until_the_film() {
    let film = metal();
    let size = [16, 16];
    let mut edit = filmed("generic");
    edit.film.clouds.grain = 0.0;
    edit.adjust.light[0] = 1.0;
    edit.film.negative.exposure = -1.0;
    let render = |edit: &Edit| {
        let source = flat(size, |_, _| [230; 3]);
        let mut image = film.upload(size, [0, 0], 64, &source).unwrap();
        film.read_rgb(&mut image, edit, size, SEED, [0, 0, 16, 16], None)
            .unwrap()[0]
    };
    assert!(render(&edit).abs_diff(230) <= 1);
}

#[test]
fn a_closed_lens_has_no_faults() {
    let mut edit = filmed("generic");
    edit.lens = Lens {
        aperture: 1.4,
        haze: 0.12,
        softness: 1.0,
        saturation: -1.0,
        ..Lens::default()
    };
    assert!(edit.lens_effects() != Default::default());
    edit.lens.aperture = 5.6;
    assert!(edit.lens_effects() == Default::default());
}

#[test]
fn haze_takes_its_light_from_the_scene() {
    let film = metal();
    let size = [64, 64];
    let render = |colour: [u8; 3], aperture: f32| {
        let source = flat(size, |x, _| if x < 48 { colour } else { [0; 3] });
        let mut edit = filmed("generic");
        edit.film.clouds.grain = 0.0;
        edit.lens.aperture = aperture;
        edit.lens.haze = 0.12;
        let mut image = film.upload(size, [0, 0], 256, &source).unwrap();
        let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
        let light = film.prepare_lens_light(&mut encoder, &image, &edit.adjust);
        film.gpu.queue.submit([encoder.finish()]);
        let rgb = film
            .read_rgb(&mut image, &edit, size, SEED, [56, 32, 1, 1], Some(&light))
            .unwrap();
        [rgb[0], rgb[1], rgb[2]]
    };
    let [bright, night] = [render([230; 3], 1.4)[0], render([40; 3], 1.4)[0]];
    assert!(bright > 80 && night < 20, "{bright} {night}");
    let [red, _, blue] = render([230, 120, 40], 1.4);
    assert!(red > blue + 10, "{red} {blue}");
    assert_eq!(render([230; 3], 5.6), [0; 3], "clean at f/5.6");
}

/// Renders the jobs listed in a JSON file, for scripts that compare or measure the film model.
///
/// Each job has `input` and `output` paths of raw RGB files, `size`, an `edit` and optionally
/// `seed`, and `gain`: the path of a raw RGB gain map, its size, and its nine ratios.
#[test]
fn write_render_jobs() {
    #[derive(serde::Deserialize)]
    struct Job {
        input: std::path::PathBuf,
        output: std::path::PathBuf,
        size: [u32; 2],
        /// Size of the whole photo, if the input is its top left corner.
        frame: Option<[u32; 2]>,
        edit: Edit,
        /// Another seed than that of the tests.
        seed: Option<u64>,
        /// An RGB gain map, its size, and the ratios that GainMap takes.
        gain: Option<(std::path::PathBuf, [u32; 2], [f32; 9])>,
    }
    let Some(jobs) = std::env::var_os("GRAINLEGIT_JOBS") else {
        return;
    };
    let jobs: Vec<Job> = serde_json::from_slice(&std::fs::read(jobs).unwrap()).unwrap();
    {
        let film = metal();
        for job in jobs {
            let rgb = std::fs::read(&job.input).unwrap();
            let rgba: Vec<_> = rgb
                .chunks_exact(3)
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                .collect();
            let mut image = film
                .upload(job.size, [0, 0], job.size[0] * 4, &rgba)
                .unwrap();
            if let Some((path, size, ratios)) = &job.gain {
                let rgb = std::fs::read(path).unwrap();
                let rgba: Vec<_> = rgb
                    .chunks_exact(3)
                    .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                    .collect();
                let map = film.gpu.upload_texture(*size, size[0] * 4, &rgba).unwrap();
                let scale = [0, 1].map(|axis| size[axis] as f32 / job.size[axis] as f32);
                let to_map = [scale[0], 0.0, 0.0, 0.0, scale[1], 0.0, 0.0, 0.0, 1.0];
                image.gain = Some(GainMap::new(&map, to_map, *ratios).unwrap());
            }
            let edit = job.edit;
            let light = edit.needs_light().then(|| {
                let mut encoder = film.gpu.device.create_command_encoder(&Default::default());
                let light = film.prepare_lens_light(&mut encoder, &image, &edit.adjust);
                film.gpu.queue.submit([encoder.finish()]);
                light
            });
            let frame = job.frame.unwrap_or(job.size);
            // With its border, if the input is all of the photo.
            let [width, height] = match job.frame {
                None => edit.framed(frame),
                Some(_) => job.size,
            };
            let whole = [0, 0, width, height];
            let rgba = film
                .read_rgba(
                    &mut image,
                    &edit,
                    frame,
                    job.seed.unwrap_or(SEED),
                    whole,
                    light.as_ref(),
                )
                .unwrap();
            // An RGB file is not clear, so prints lie on an off-white there.
            let rgb: Vec<u8> = rgba
                .chunks_exact(4)
                .flat_map(|p| {
                    let alpha = f32::from(p[3]) / 255.0;
                    let below = [233.0, 230.0, 223.0];
                    [0, 1, 2]
                        .map(|i| (f32::from(p[i]) * alpha + below[i] * (1.0 - alpha)).round() as u8)
                })
                .collect();
            std::fs::write(&job.output, rgb).unwrap();
        }
    }
}

#[test]
fn a_print_with_a_border_is_clear_beside_its_sheet() {
    let film = metal();
    let size = [508, 300];
    for (id, border) in [
        ("gloss", 12.0),
        ("linen", 12.0),
        ("wool", 1.0),
        ("gloss", 0.0),
    ] {
        let mut edit = mounted(id, 0, 0.0);
        edit.mount.border = border;
        edit.mount.lit = true;
        edit.mount.dust = 3.0;
        assert_eq!(edit.is_clear(), border > 0.0);
        let photo = flat(size, |_, _| [190; 3]);
        let mut image = film.upload(size, [0, 0], size[0] * 4, &photo).unwrap();
        let [width, height] = edit.framed(size);
        let whole = [0, 0, width, height];
        let rgba = film.read_rgba(&mut image, &edit, size, SEED, whole, None);
        let rgba = rgba.unwrap();
        let at = |x: u32, y: u32| &rgba[((y * width + x) * 4) as usize..][..4];
        assert_eq!(at(width / 2, height / 2)[3], 255);
        if border == 0.0 {
            assert!(rgba.chunks_exact(4).all(|pixel| pixel[3] == 255), "{id}");
            continue;
        }
        let rim = (0..width).flat_map(|x| [[x, 0], [x, height - 1]]);
        let rim = rim.chain((0..height).flat_map(|y| [[0, y], [width - 1, y]]));
        // Loose threads may reach it, but no shadow does.
        let shadow = rim.map(|[x, y]| at(x, y)).filter(|p| p[..3] == [0; 3]);
        assert!(shadow.map(|p| p[3]).max() <= Some(2), "{id} {border}");
        // The lamp is on the left, so there is more shadow on the right.
        let dark = |xs: std::ops::Range<u32>| -> u32 {
            let beside = xs.flat_map(|x| (0..height).map(move |y| (x, y)));
            let shadow = beside.map(|(x, y)| at(x, y)).filter(|p| p[..3] == [0; 3]);
            shadow.map(|p| u32::from(p[3])).sum()
        };
        let room = (edit.inset(size) / 2).min(12);
        let [left, right] = [dark(0..room), dark(width - room..width)];
        assert!(right > left && right > 0, "{id} {border}: {left} {right}");
    }
}

/// Prints with a border and folds, of every kind of sheet.
fn mounted(id: &str, folds: u32, wear: f64) -> Edit {
    let mut edit = filmed("");
    edit.film.print.paper = place(id);
    edit.mount = crate::Mount {
        border: 12.0,
        exposed: true,
        folds,
        wear,
        tears: 4,
        torn: 1,
        ..Default::default()
    };
    edit
}

/// RGBA pixels on black, as RGB.
fn on_black(rgba: &[u8]) -> Vec<u8> {
    let pixels = rgba.chunks_exact(4);
    let shown = pixels.map(|p| [0, 1, 2].map(|i| (u32::from(p[i]) * u32::from(p[3]) / 255) as u8));
    shown.flatten().collect()
}

#[test]
fn a_tile_shows_the_same_sheet_as_the_whole_print() {
    let film = metal();
    let size = [900, 700];
    let rgba: Vec<u8> = (0..size[0] * size[1])
        .flat_map(|i| {
            let (x, y) = (i % size[0], i / size[0]);
            [
                (x / 4) as u8,
                (y / 3) as u8,
                if x / 90 % 2 == 0 { 60 } else { 180 },
                255,
            ]
        })
        .collect();
    for (id, folds) in [
        ("gloss", 0),
        ("matte", 0),
        ("cinema", 1),
        ("fibre", 2),
        ("platinum", 3),
        ("cotton", 2),
        ("linen", 2),
        ("wool", 0),
    ] {
        let mut edit = mounted(id, folds, 0.8);
        // Crumpled, so that a tile has to look far beside itself.
        edit.film.print.making.wrinkles = 3.0;
        let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
        let [width, height] = edit.framed(size);
        let whole = film
            .read_rgba(&mut image, &edit, size, SEED, [0, 0, width, height], None)
            .unwrap();
        if let Some(folder) = std::env::var_os("GRAINLEGIT_SCREENS") {
            let ppm = [
                format!("P6 {width} {height} 255\n").as_bytes(),
                &on_black(&whole),
            ]
            .concat();
            std::fs::write(
                std::path::Path::new(&folder).join(format!("mount-{id}.ppm")),
                ppm,
            )
            .unwrap();
        }
        if let Some(folder) = std::env::var_os("GRAINLEGIT_SCREENS") {
            let mut close = edit;
            close.film.print.paper_size = 80.0;
            let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            let [width, height] = close.framed(size);
            let rgb = film
                .read_rgb(&mut image, &close, size, SEED, [0, 0, width, height], None)
                .unwrap();
            let ppm = [format!("P6 {width} {height} 255\n").as_bytes(), &rgb].concat();
            let name = format!("mount-close-{id}.ppm");
            std::fs::write(std::path::Path::new(&folder).join(name), ppm).unwrap();
        }
        // The lower right corner, with its border.
        let first = [500, 400];
        let part: Vec<u8> = (first[1]..size[1])
            .flat_map(|y| {
                let row = (y * size[0]) as usize * 4;
                &rgba[row + first[0] as usize * 4..row + size[0] as usize * 4]
            })
            .copied()
            .collect();
        let extent = [size[0] - first[0], size[1] - first[1]];
        let mut tile = film.upload(extent, first, extent[0] * 4, &part).unwrap();
        let pad = edit.padding(size).unwrap();
        let inset = edit.inset(size);
        let area = [pad, pad, extent[0] + inset - pad, extent[1] + inset - pad];
        let tile = film
            .read_rgba(&mut tile, &edit, size, SEED, area, None)
            .unwrap();
        let start = [first[0] + inset + pad, first[1] + inset + pad];
        let expected: Vec<u8> = (start[1]..height)
            .flat_map(|y| {
                let row = (y * width) as usize * 4;
                &whole[row + start[0] as usize * 4..row + width as usize * 4]
            })
            .copied()
            .collect();
        // A GPU reads between pixels with few digits, which a tile may round differently.
        let allowed = u8::from(edit.moves(size) > 0);
        assert_close(&on_black(&tile), &on_black(&expected), 2, area[2], 3, id);
        // At the rim, colours are divided by alpha and multiplied again, which rounds them twice.
        // Where the sheet is whole, they are exact.
        let whole = |pixels: &[u8]| -> Vec<u8> {
            let pairs = pixels.chunks_exact(4).zip(expected.chunks_exact(4));
            let whole = pairs.map(|(p, e)| {
                if e[3] == 255 {
                    [p[0], p[1], p[2]]
                } else {
                    [0; 3]
                }
            });
            whole.flatten().collect()
        };
        assert_close(&whole(&tile), &whole(&expected), allowed, area[2], 3, id);
    }
}

#[test]
fn no_two_prints_are_worn_alike() {
    let film = metal();
    let size = [900, 700];
    let rgba = [20, 20, 20, 255].repeat(900 * 700);
    for paper in &PAPERS {
        let mut edit = mounted(paper.id, 0, 0.0);
        edit.mount.tears = 0;
        edit.mount.lit = true;
        let [width, height] = edit.framed(size);
        // How many pixels of the dark picture have something pale on them.
        let inset = edit.inset(size) as usize;
        let specks = |edit: &Edit, seed: u64| -> Vec<usize> {
            let mut image = film.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            let rgb = film
                .read_rgb(&mut image, edit, size, seed, [0, 0, width, height], None)
                .unwrap();
            let at = |x: usize, y: usize| i32::from(rgb[(y * width as usize + x) * 3 + 1]);
            (inset + 8..height as usize - inset - 8)
                .flat_map(|y| (inset + 8..width as usize - inset - 8).map(move |x| (x, y)))
                .filter(|&(x, y)| at(x, y) > (at(x - 4, y) + at(x + 4, y)) / 2 + 40)
                .map(|(x, y)| y * width as usize + x)
                .collect()
        };
        let [one, again, other] = [5, 5, 6].map(|seed| specks(&edit, seed));
        assert_eq!(one, again, "{}", paper.id);
        assert!(one.len() > 10, "{}: {}", paper.id, one.len());
        let shared = one.iter().filter(|at| other.binary_search(at).is_ok());
        assert!(4 * shared.count() < one.len(), "{}", paper.id);
        edit.mount.dust = 3.0;
        let many = specks(&edit, 5);
        assert!(many.len() > 3 * one.len() / 2, "{}", paper.id);
        // What was there stays, but another speck may lie next to it.
        let kept = one.iter().filter(|at| many.binary_search(at).is_ok());
        assert!(10 * kept.count() > 7 * one.len(), "{}", paper.id);
        edit.mount.dust = 0.0;
        assert!(specks(&edit, 5).len() < one.len() / 4, "{}", paper.id);
    }
}

/// A print that was kept in this way, as a place in AGING.
fn kept(id: &str, aging: u32, age: f64, yellowing: f64) -> Edit {
    let mut edit = mounted(id, 0, 0.0);
    edit.mount.tears = 0;
    edit.mount.exposed = false;
    edit.mount.lit = true;
    edit.mount.dust = 0.0;
    edit.mount.aging = aging;
    edit.mount.age = age;
    edit.mount.yellowing = yellowing;
    edit.film.clouds.grain = 1e-7;
    edit
}

#[test]
fn a_print_gets_old_the_same_in_tiles() {
    let film = metal();
    let size = [900, 700];
    let rgba = [60, 70, 90, 255].repeat(900 * 700);
    for (id, aging) in [
        ("gloss", 1),
        ("cinema", 2),
        ("fibre", 2),
        ("cotton", 3),
        ("linen", 3),
        ("wool", 3),
    ] {
        // Of an ordinary print, and close enough for the blurs of the paper.
        for length in [250.0, 20.0] {
            let mut edit = kept(id, aging, 0.9, 0.3);
            edit.film.print.paper_size = length;
            edit.mount.border = 0.0;
            let render = |[x, y, width, height]: [u32; 4]| {
                let rgba = &rgba[..(4 * width * height) as usize];
                let mut image = film
                    .upload([width, height], [x, y], 4 * width, rgba)
                    .unwrap();
                film.read_rgb(&mut image, &edit, size, SEED, [0, 0, width, height], None)
                    .unwrap()
            };
            let whole = render([0, 0, 900, 700]);
            let pad = edit.padding(size).unwrap() as usize;
            let tile = render([500, 400, 400, 300]);
            for y in pad..300 {
                let row = 3 * ((400 + y) * 900 + 500 + pad)..3 * ((401 + y) * 900);
                let own = 3 * (y * 400 + pad)..3 * ((y + 1) * 400);
                assert_same(&tile[own], &whole[row], 400 - pad as u32, 3, id);
            }
        }
    }
}

/// The promises of the two sliders.
#[test]
fn age_moves_damage_and_yellowing_only_moves_yellow() {
    let film = metal();
    let size = [900, 600];
    let rgba = [60, 70, 90, 255].repeat(900 * 600);
    let render = |edit: &Edit| {
        let mut image = film.upload(size, [0, 0], 3600, &rgba).unwrap();
        let [width, height] = edit.framed(size);
        let whole = [0, 0, width, height];
        let rgb = film.read_rgb(&mut image, edit, size, SEED, whole, None);
        rgb.unwrap()
    };
    let new = render(&kept("cinema", 0, 1.0, 1.0));
    assert!(render(&kept("cinema", 2, 0.0, 1.0)) == new, "no age");
    assert!(
        render(&kept("linen", 2, 1.0, 1.0)) == render(&kept("linen", 0, 1.0, 1.0)),
        "cloth has no gelatin"
    );
    // Behind glass, a place is as it was, or damaged for good. Nothing fades in.
    let changed = |rgb: &[u8]| -> Vec<bool> {
        let pairs = rgb.chunks(3).zip(new.chunks(3));
        pairs
            .map(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 40))
            .collect()
    };
    let ages = [0.4, 0.7, 1.0].map(|age| changed(&render(&kept("cinema", 1, age, 0.2))));
    let counts = ages
        .each_ref()
        .map(|age| age.iter().filter(|&&gone| gone).count());
    assert!(counts.is_sorted_by(|a, b| a < b), "{counts:?}");
    for (young, old) in [(&ages[0], &ages[1]), (&ages[1], &ages[2])] {
        let healed = young.iter().zip(old).filter(|&(&a, &b)| a && !b).count();
        let gone = young.iter().filter(|&&gone| gone).count();
        assert!(healed < gone / 10, "{healed} of {gone} healed");
    }
    // Without yellowing, the middle keeps its colour, and what came off is the same.
    let [little, much] = [0.0, 1.0].map(|depth| render(&kept("cinema", 2, 1.0, depth)));
    let width = kept("cinema", 2, 1.0, 0.0).framed(size)[0] as usize;
    let middle = 3 * ((new.len() / 3 / width / 2) * width + width / 2);
    assert_eq!(little[middle..middle + 3], new[middle..middle + 3]);
    assert!(much[middle + 2] < new[middle + 2]);
    let lost = |rgb: &[u8]| -> Vec<bool> {
        // The picture is dark, and the base is not.
        let pairs = rgb.chunks(3).zip(new.chunks(3));
        pairs.map(|(a, b)| b[0] < 110 && a[0] > 150).collect()
    };
    let [little, much] = [lost(&little), lost(&much)];
    let count = little.iter().filter(|&&gone| gone).count();
    let apart = little.iter().zip(&much).filter(|(a, b)| a != b).count();
    assert!(count > 100 && apart < count / 10, "{apart} of {count}");
}

/// Sun and damp come from one side. What the cover kept is as it was.
#[test]
fn cloth_fades_and_frays_from_one_side() {
    let film = metal();
    let size = [900, 600];
    let rgba = [60, 70, 90, 255].repeat(900 * 600);
    let render = |edit: &Edit| {
        let mut image = film.upload(size, [0, 0], 3600, &rgba).unwrap();
        let [width, height] = edit.framed(size);
        let whole = [0, 0, width, height];
        let rgb = film.read_rgb(&mut image, edit, size, SEED, whole, None);
        rgb.unwrap()
    };
    let light = |rgb: &[u8]| rgb.iter().map(|&v| u64::from(v)).sum::<u64>();
    for id in ["cotton", "linen", "wool"] {
        let new = render(&kept(id, 0, 1.0, 0.0));
        assert!(render(&kept(id, 3, 0.0, 1.0)) == new, "{id}: no age");
        assert!(render(&kept(id, 2, 1.0, 1.0)) == new, "{id}: no gelatin");
        let same = |old: &[u8]| {
            let pairs = old.chunks(3).zip(new.chunks(3));
            pairs.filter(|(a, b)| a == b).count() as f64 / (new.len() / 3) as f64
        };
        let [young, old] = [0.4, 1.0].map(|age| render(&kept(id, 3, age, 0.0)));
        assert!(same(&old) > 0.4, "{id}: {} is as it was", same(&old));
        assert!(same(&young) > same(&old) && same(&young) < 0.98, "{id}");
        // With all of it in the sun, the picture is paler everywhere.
        let faded = render(&kept(id, 3, 1.0, 1.0));
        assert!(same(&faded) < 0.3, "{id}: {}", same(&faded));
        assert!(light(&faded) > light(&new), "{id}");
    }
}
