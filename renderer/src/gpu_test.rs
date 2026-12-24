use crate::edit::{Edit, Lens};
use crate::gain::GainMap;
use crate::gpu::{Gpu, Image};
use crate::preview::{Frame, Photo, Presenter};

const SEED: u64 = 457;

#[test]
fn adjustment_curve_interpolates_smoothly_without_overshoot() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let rgba: Vec<_> = (0..=255u8).flat_map(|v| [v, v, v, 255]).collect();
        let mut image = gpu.upload([256, 1], [0, 0], 1024, &rgba).unwrap();
        let mut edit = Edit::default();
        edit.film.grain = 0.0;
        let red_knots = [0.0, 0.25, 0.875, 0.75, 1.0];
        for (knot, red) in edit.adjust.curves.iter_mut().zip(red_knots) {
            knot[1] = red;
        }

        let rgb = gpu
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
    });
}

#[test]
fn stock_strength_blends_with_the_generic_profile() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let rgba: Vec<_> = (0..=255u8).flat_map(|v| [v, 140, 255 - v, 255]).collect();
        let size = [256, 1];
        let mut image = gpu.upload(size, [0, 0], 1024, &rgba).unwrap();
        let mut edit = Edit::default();
        let mut render = |edit: &Edit| {
            gpu.read_rgb(&mut image, edit, size, SEED, [0, 0, 256, 1], None)
                .unwrap()
        };

        let generic = render(&edit);
        edit.film.set("--negative-stock", "ultramax-400").unwrap();
        let full = render(&edit);
        edit.film.stock_strength = 0.5;
        let half = render(&edit);
        edit.film.stock_strength = 0.0;
        assert_eq!(render(&edit), generic);

        let distance_from_generic = |rgb: &[u8]| -> u32 {
            rgb.iter()
                .zip(&generic)
                .map(|(current, base)| u32::from(current.abs_diff(*base)))
                .sum()
        };
        assert!(distance_from_generic(&half) > 0);
        assert!(distance_from_generic(&half) < distance_from_generic(&full));
        edit.film.stock_strength = 1.0;
        assert_eq!(render(&edit), full);
        edit.film.stock_strength = 2.0;
        let double = render(&edit);
        assert!(distance_from_generic(&double) > distance_from_generic(&full));
    });
}

#[test]
fn negative_preserves_grain_across_bands_and_viewport_crops() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let [width, height] = [3809, 113];
        let source = pixels(width, height, 0);
        let mut full = gpu
            .upload([width, height], [0, 0], width * 4, &source)
            .unwrap();
        let full_scan = scan(&gpu, &mut full, [width, height]);
        assert_ne!(full_scan, source);
        let crop_size = [203, 103];
        let origin = [1801, 5];
        let portrait = pixels(crop_size[0], crop_size[1], origin[0]);
        let mut crop = gpu
            .upload(crop_size, origin, crop_size[0] * 4, &portrait)
            .unwrap();
        let crop_scan = scan(&gpu, &mut crop, [width, height]);
        for y in 4..crop_size[1] - 4 {
            let full_index = ((y + origin[1]) * width + origin[0] + 4) as usize * 4;
            let crop_index = (y * crop_size[0] + 4) as usize * 4;
            let length = (crop_size[0] as usize - 8) * 4;
            assert_eq!(
                &full_scan[full_index..full_index + length],
                &crop_scan[crop_index..crop_index + length]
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
            lens_light: None,
        };
        let presenter = Presenter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let extent = wgpu::Extent3d {
            width: 23,
            height: 19,
            depth_or_array_layers: 1,
        };
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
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
        let [x, y] = [1891, 41];
        let mut frame = Frame {
            edit: Edit::default(),
            compare: false,
            center: [x as f32 + 11.5, y as f32 + 9.5],
            scale: 1.0,
            use_detail: true,
            preview_to_source: None,
            live: false,
        };
        for expected in [&full_scan, &source] {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            presenter
                .encode(
                    &gpu,
                    &mut encoder,
                    &target_view,
                    [extent.width, extent.height],
                    Some(&mut photo),
                    &frame,
                )
                .unwrap();
            let actual = read(&gpu, encoder, &target, extent);
            for row in 0..extent.height {
                let offset = 4 * ((y + row) * width + x) as usize;
                let length = 4 * extent.width as usize;
                let start = row as usize * length;
                assert_eq!(
                    &actual[start..start + length],
                    &expected[offset..offset + length]
                );
            }
            frame.compare = true;
        }

        // The crop editor mirrors the cached Fit image in the presentation pass.
        frame.center[0] = width as f32 - frame.center[0];
        frame.preview_to_source = Some([-1.0, 0.0, width as f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        frame.compare = false;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        presenter
            .encode(
                &gpu,
                &mut encoder,
                &target_view,
                [extent.width, extent.height],
                Some(&mut photo),
                &frame,
            )
            .unwrap();
        let actual = read(&gpu, encoder, &target, extent);
        for row in 0..extent.height {
            for column in 0..extent.width {
                let source_column = x + extent.width - 1 - column;
                let offset = 4 * ((y + row) * width + source_column) as usize;
                let start = 4 * (row * extent.width + column) as usize;
                assert_eq!(&actual[start..start + 4], &full_scan[offset..offset + 4]);
            }
        }
    });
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

fn scan(gpu: &Gpu, image: &mut Image, size: [u32; 2]) -> Vec<u8> {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    gpu.encode(&mut encoder, image, &Edit::default(), size, SEED, None)
        .unwrap();
    read(gpu, encoder, &image.output, image.extent)
}

fn read(
    gpu: &Gpu,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    extent: wgpu::Extent3d,
) -> Vec<u8> {
    let row_bytes = extent.width * 4;
    let stride = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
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
    let submission = gpu.queue.submit([encoder.finish()]).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
    gpu.device.poll(crate::gpu::wait_for(submission)).unwrap();
    receiver.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| &row[..row_bytes as usize])
        .copied()
        .collect()
}

#[test]
fn optical_print_matches_reference_and_tiled_readback() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let width = 1503;
        let height = 93;
        let input = |origin: u32, w: u32| -> Vec<u8> {
            (0..height)
                .flat_map(|_| {
                    (origin..origin + w).flat_map(|x| {
                        if x < 750 {
                            [128, 128, 128, 255]
                        } else {
                            [143, 112, 94, 255]
                        }
                    })
                })
                .collect()
        };
        let mut full = gpu
            .upload([width, height], [0, 0], width * 4, &input(0, width))
            .unwrap();
        let left = 720;
        let tile_width = 70;
        let mut tile = gpu
            .upload(
                [tile_width, height],
                [left, 0],
                tile_width * 4,
                &input(left, tile_width),
            )
            .unwrap();
        for (print_medium, expected) in [
            (1, [69.1574, 59.9647, 50.4431]),
            (2, [57.9931, 45.2539, 33.3194]),
        ] {
            let edit = Edit {
                film: grainlegit::Settings {
                    print_medium,
                    grain_colour: 0.25,
                    negative_stock: 1,
                    exposure: -0.25,
                    print_exposure: 0.4,
                    print_lights: [0.12, -0.08, 0.0],
                    enlarger_blur: 38.0,
                    scan_blur: 0.8,
                    scan_aperture: 1.5,
                    ..Default::default()
                },
                ..Default::default()
            };
            let scan = gpu
                .read_rgb(
                    &mut full,
                    &edit,
                    [width, height],
                    SEED,
                    [0, 0, width, height],
                    None,
                )
                .unwrap();
            let crop = gpu
                .read_rgb(
                    &mut tile,
                    &edit,
                    [width, height],
                    SEED,
                    [12, 0, 40, height],
                    None,
                )
                .unwrap();
            for (index, row) in scan.chunks_exact(width as usize * 3).enumerate() {
                let start = (left as usize + 12) * 3;
                assert_eq!(
                    &row[start..start + 120],
                    &crop[index * 120..(index + 1) * 120]
                );
            }
            let mut sum = [0.0; 3];
            for pixel in scan.chunks_exact(3) {
                for i in 0..3 {
                    sum[i] += f64::from(pixel[i]);
                }
            }
            let found = sum.map(|sum| sum / f64::from(width * height));
            eprintln!("Print {print_medium}: {found:?}");
            // Values calculated by the reference Metal renderer with the same settings.
            for (result, reference) in found.into_iter().zip(expected) {
                assert!((result - reference).abs() < 0.35);
            }
        }
    });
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
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let mut image = gpu
            .upload([WIDTH, HEIGHT], [0, 0], WIDTH * 4, &rgba)
            .unwrap();
        let clean = Edit {
            film: grainlegit::Settings {
                grain: 0.0,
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
                e.film.grain = 0.45;
                e.film.grain_colour = 0.25;
            }),
            ("grain-default", |e| {
                e.film.grain = 1.0;
                e.film.grain_colour = 0.25;
            }),
            ("grain-high", |e| {
                e.film.grain = 2.4;
                e.film.grain_colour = 0.25;
            }),
            ("film-35", |e| {
                e.film.grain = 1.0;
                e.film.grain_colour = 0.25;
            }),
            ("film-120", |e| {
                e.film.grain = 1.0;
                e.film.grain_colour = 0.25;
                e.film.negative_width = 56.0;
            }),
            ("portra", |e| e.film.negative_stock = 1),
            ("camera-plus", |e| {
                e.film.negative_stock = 1;
                e.film.exposure = 1.0;
            }),
            ("paper", |e| {
                e.film.print_medium = 1;
                e.film.print_grain = 0.0;
            }),
            ("paper-plus", |e| {
                e.film.print_medium = 1;
                e.film.print_grain = 0.0;
                e.film.print_exposure = 1.0;
            }),
            ("print-film", |e| {
                e.film.print_medium = 2;
                e.film.print_grain = 0.0;
            }),
            ("scan-aperture", |e| e.film.scan_aperture = 5.0),
            ("enlarger-blur", |e| {
                e.film.print_medium = 1;
                e.film.print_grain = 0.0;
                e.film.enlarger_blur = 150.0;
                e.film.enlargement = 1.0;
            }),
        ];
        for &(name, change) in changes {
            let mut edit = clean;
            change(&mut edit);
            scenarios.push((name, edit));
        }
        for (name, edit) in scenarios {
            // Model an interior viewport of a 6000 px long source at 100%.
            let rgb = gpu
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
    });
}

#[test]
fn grain_strength_and_tone_scale_grain_and_keep_the_mean() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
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
        let mut image = gpu
            .upload([width, height], [0, 0], width * 4, &source)
            .unwrap();
        let mut stats = |strength: f64, tone: f64| {
            let edit = Edit {
                film: grainlegit::Settings {
                    grain_colour: 0.25,
                    grain_size: 4.0,
                    grain_strength: strength,
                    grain_tone: tone,
                    ..Default::default()
                },
                ..Default::default()
            };
            let rgb = gpu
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
        eprintln!("base {dark:?} {light:?} half {weak_dark:?} {weak_light:?} highlights {tone_dark:?} {tone_light:?}");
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
    });
}

#[test]
fn lens_stops_down_and_uses_one_full_frame_light_map_for_tiles() {
    pollster::block_on(async {
        use crate::edit::Lens;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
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
        let mut full = gpu
            .upload(size, [0, 0], width * 4, &source([0, 0], size))
            .unwrap();
        let clean = Edit {
            film: grainlegit::Settings {
                grain: 0.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let light =
            gpu.prepare_lens_light(&mut encoder, &full, &clean.adjust, clean.film.film_model);
        gpu.queue.submit([encoder.finish()]);
        let rect = [0, 0, width, height];
        let mut render = |lens| {
            gpu.read_rgb(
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
            ghosts: 1.0,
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
        assert!(
            pixel(&open, 610, 420)[1] > 86,
            "the ghost should appear opposite the lamp"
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
        let expected = gpu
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
            gpu.read_rgb(&mut full, &closed, size, SEED, rect, None)
                .unwrap()
        );
        assert_eq!(pixel(&expected, 407, 287), [8; 3]);
        let centre = pixel(&expected, width / 2, height / 2);
        assert!(centre[0] > centre[2]);
        let resized_film = Edit {
            film: grainlegit::Settings {
                negative_width: 56.0,
                ..edit.film
            },
            ..edit
        };
        assert_eq!(
            expected,
            gpu.read_rgb(&mut full, &resized_film, size, SEED, rect, Some(&light))
                .unwrap()
        );

        let edit = Edit {
            adjust: crate::edit::Adjust {
                tones: [0.0, 0.0, 0.0, 0.5],
                ..edit.adjust
            },
            film: grainlegit::Settings {
                grain: 0.4,
                grain_colour: 0.25,
                ..edit.film
            },
            ..edit
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let light = gpu.prepare_lens_light(&mut encoder, &full, &edit.adjust, edit.film.film_model);
        gpu.queue.submit([encoder.finish()]);
        let expected = gpu
            .read_rgb(&mut full, &edit, size, SEED, rect, Some(&light))
            .unwrap();
        let origin = [540, 310];
        let tile_size = [270, 250];
        let mut tile = gpu
            .upload(
                tile_size,
                origin,
                tile_size[0] * 4,
                &source(origin, tile_size),
            )
            .unwrap();
        let pad = edit.padding(size).unwrap();
        let inner = [pad, pad, tile_size[0] - 2 * pad, tile_size[1] - 2 * pad];
        let tiled = gpu
            .read_rgb(&mut tile, &edit, size, SEED, inner, Some(&light))
            .unwrap();
        for (y, row) in tiled.chunks_exact((inner[2] * 3) as usize).enumerate() {
            let i = ((origin[1] as usize + y + pad as usize) * width as usize
                + (origin[0] + pad) as usize)
                * 3;
            assert_eq!(row, &expected[i..i + row.len()]);
        }
    });
}

#[test]
fn source_warp_composites_premultiplied_layers_before_geometry() {
    pollster::block_on(async {
        use crate::source::{Patch, PatchGrain};

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let rgba = [
            20, 30, 40, 255, 80, 80, 80, 255, 100, 120, 140, 255, 20, 30, 40, 255, 80, 80, 80, 255,
            100, 120, 140, 255,
        ];
        let input = gpu.upload_texture([3, 2], 12, &rgba).unwrap();
        let fill = gpu.upload_texture([1, 1], 4, &[96, 24, 0, 128]).unwrap();
        let detail = gpu
            .upload_texture([1, 1], 4, &[144, 128, 128, 255])
            .unwrap();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.source
            .composite(
                &gpu,
                &mut encoder,
                &input,
                [0.0, 0.0, 1.0, 1.0],
                Patch {
                    fill: &fill,
                    detail: Some(&detail),
                    destination: [1.0, 0.0, 2.0, 2.0],
                    noise: [0.0; 4],
                    seed: 0,
                    grain: PatchGrain::default(),
                },
            )
            .unwrap();
        let transform = [-1.0, 0.0, 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let warped = gpu
            .source
            .warp(
                &gpu,
                &mut encoder,
                Some(input),
                [4, 2],
                Some(transform),
                false,
            )
            .unwrap();
        let rgb = gpu
            .read_rgb_texture(encoder, &warped, [0, 0, 4, 2])
            .unwrap();
        let expected = [100, 120, 140, 144, 64, 40, 20, 30, 40, 0, 0, 0];
        for row in rgb.chunks_exact(expected.len()) {
            assert!(
                row.iter()
                    .zip(expected)
                    .all(|(&got, want)| got.abs_diff(want) <= 1),
                "{row:?}"
            );
        }
    });
}

#[test]
fn retouch_grain_and_legacy_noise_match_across_tiles() {
    pollster::block_on(async {
        use crate::source::{Patch, PatchGrain};

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let fill = gpu
            .upload_texture([1, 1], 4, &[150, 150, 150, 255])
            .unwrap();
        let mut grain = PatchGrain {
            unit: 1.25,
            tone_mean: 128.0,
            tone_slope: 0.01,
            amplitudes: [[4.0, 6.0, 8.0, 0.0]; 4],
            mix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.3, 0.95, 0.0, 0.0],
                [0.1, 0.0, 0.99, 0.0],
            ],
            normalization: [1.0, 2.5, 2.5, 2.5],
        };
        for noise in [[0.0; 4], [3.0, 10.0, 12.0, 6.0]] {
            let render = |left: u32, width: u32| {
                let height = 13;
                let data = [25u8, 25, 25, 255].repeat((width * height) as usize);
                let source = gpu
                    .upload_texture([width, height], width * 4, &data)
                    .unwrap();
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                gpu.source
                    .composite(
                        &gpu,
                        &mut encoder,
                        &source,
                        [left as f32, 42.0, 1.0, 1.0],
                        Patch {
                            fill: &fill,
                            detail: None,
                            destination: [-(left as f32), 0.0, 37.0 - left as f32, height as f32],
                            noise,
                            seed: 0x87654321,
                            grain,
                        },
                    )
                    .unwrap();
                gpu.read_rgb_texture(encoder, &source, [0, 0, width, height])
                    .unwrap()
            };
            let full = render(0, 37);
            let first = render(0, 15);
            let second = render(15, 22);
            assert!(full.iter().any(|&v| v < 145));
            assert!(full.iter().any(|&v| v > 155));
            for (row, (left, right)) in full
                .chunks_exact(111)
                .zip(first.chunks_exact(45).zip(second.chunks_exact(66)))
            {
                assert!(row
                    .iter()
                    .zip(left.iter().chain(right))
                    .all(|(a, b)| a.abs_diff(*b) <= 1));
            }
            grain = PatchGrain::default();
        }
    });
}

#[test]
fn white_balance_uses_linear_light() {
    use crate::source::white_balance;
    let sampled = white_balance(&[96, 96, 96, 160, 160, 160]).unwrap();
    assert!((sampled[0] * 255.0 - 132.9).abs() < 0.3, "{sampled:?}");
    assert_eq!(&sampled[3..], &[1.0; 3]);
    let warmed = white_balance(&[180, 100, 60]).unwrap();
    assert!(warmed[3] < 1.0 && warmed[4] > 1.0 && warmed[5] > warmed[4]);
    assert!(white_balance(&[0, 0, 0]).is_err());
}

#[test]
fn baked_grain_residual_matches_two_independent_renders() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        let pixels = [120, 110, 95, 255].repeat(128 * 64);
        let upload = || gpu.upload([128, 64], [128, 32], 128 * 4, &pixels).unwrap();
        let region = [12, 12, 80, 32];
        let frame = [1024, 720];
        for film_model in [1, 2] {
            let mut edit = Edit::default();
            edit.film.film_model = film_model;
            edit.film.negative_stock = 2;
            let grainy = gpu
                .read_rgb(&mut upload(), &edit, frame, SEED, region, None)
                .unwrap();
            let encoded = gpu
                .read_grain_residual(&mut upload(), &edit, frame, SEED, region)
                .unwrap();
            edit.film.grain = 0.0;
            let clean = gpu
                .read_rgb(&mut upload(), &edit, frame, SEED, region, None)
                .unwrap();

            assert!(encoded.iter().any(|&v| v != 128));
            for ((&with, &without), &residual) in grainy.iter().zip(&clean).zip(&encoded) {
                let expected = (i16::from(with) - i16::from(without) + 128).clamp(0, 255) as u8;
                assert_eq!(residual, expected);
            }
        }
    });
}

#[test]
fn live_preview_matches_exact_grain() {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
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
            let mut image = gpu.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            gpu.read_rgb(&mut image, edit, size, SEED, whole, None)
                .unwrap()
        };
        let live = |from: &Edit, to: &Edit| {
            let mut image = gpu.upload(size, [0, 0], size[0] * 4, &rgba).unwrap();
            image.interactive = true;
            gpu.read_rgb(&mut image, from, size, SEED, whole, None)
                .unwrap();
            // Another live frame first: approximations must not build on each other.
            let mut passing = *from;
            passing.adjust.light[0] = 0.3;
            for edit in [&passing, to] {
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                assert!(gpu
                    .encode_live(&mut encoder, &mut image, edit, size, SEED, None)
                    .unwrap());
                gpu.queue.submit([encoder.finish()]);
            }
            let encoder = gpu.device.create_command_encoder(&Default::default());
            gpu.read_rgb_texture(encoder, &image.output, whole).unwrap()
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

        for (film_model, stock, colour) in [
            (1, "generic", 1.0),
            (1, "generic", 0.4),
            (1, "portra-400", 0.4),
            (2, "generic", 1.0),
            (2, "portra-400", 0.4),
            (2, "vision3-500t", 0.25),
        ] {
            let mut start = Edit::default();
            start.film.film_model = film_model;
            start.film.set("--negative-stock", stock).unwrap();
            start.film.grain_colour = colour;
            start.film.grain_size = 6.0; // Strong grain, so errors in it stand out.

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
                ("film exposure", change(|e| e.film.exposure = 1.0)),
                ("development", change(|e| e.film.development = 1.0)),
                (
                    "vignette",
                    change(|e| {
                        e.lens.aperture = 1.4;
                        e.lens.vignette = -1.0;
                    }),
                ),
                ("grain colour", change(|e| e.film.grain_colour = 0.1)),
                ("grain strength", change(|e| e.film.grain_strength = 1.5)),
            ] {
                let approximate = live(&start, &edit);
                let expected = exact(&edit);
                for tone in 0..8 {
                    let (mean, grain) = measure(&approximate, tone);
                    let (exact_mean, exact_grain) = measure(&expected, tone);
                    eprintln!("{stock} {colour} {name} {tone}: mean {mean:.1}/{exact_mean:.1} grain {grain:.2}/{exact_grain:.2}");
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
        for (film_model, (grain, grain_size)) in
            [1, 2].into_iter().flat_map(|m| drafts.map(|d| (m, d)))
        {
            let mut edit = Edit::default();
            edit.film.film_model = film_model;
            edit.film.grain = grain;
            edit.film.grain_size = grain_size;
            let mut start = Edit::default();
            start.film.film_model = film_model;
            let approximate = live(&start, &edit);
            let expected = exact(&edit);
            for tone in 0..8 {
                let (mean, grain_rms) = measure(&approximate, tone);
                let (exact_mean, exact_rms) = measure(&expected, tone);
                eprintln!("draft {grain} {grain_size} {tone}: mean {mean:.1}/{exact_mean:.1} grain {grain_rms:.2}/{exact_rms:.2}");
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
    });
}

async fn metal() -> Gpu {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = instance.request_adapter(&Default::default()).await.unwrap();
    Gpu::new(&adapter).await.unwrap()
}

/// An edit in the current film model.
fn current(stock: &str) -> Edit {
    let mut edit = Edit::default();
    edit.film.film_model = grainlegit::FILM_MODEL;
    edit.film.set("--negative-stock", stock).unwrap();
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
fn black_has_neutral_grain_without_a_lift() {
    let gpu = pollster::block_on(metal());
    let size = [256, 256];
    let whole = [0, 0, 256, 256];
    for stock in ["generic", "portra-800", "vision3-500t"] {
        for (colour, strength) in [(1.0, 1.0), (0.25, 1.0), (0.25, 2.0)] {
            let mut edit = current(stock);
            edit.film.grain_size = 3.0;
            edit.film.grain_colour = colour;
            edit.film.grain_strength = strength;
            let mut image = gpu
                .upload(size, [0, 0], 1024, &flat(size, |_, _| [0; 3]))
                .unwrap();
            let rgb = gpu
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

            edit.film.grain = 0.0;
            let mut image = gpu
                .upload(size, [0, 0], 1024, &flat(size, |_, _| [0; 3]))
                .unwrap();
            let clean = gpu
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
    let gpu = pollster::block_on(metal());
    let size = [600, 400];
    let photo = |x: u32, y: u32| {
        let edge = if (x / 50 + y / 40) % 2 == 0 { 30 } else { 220 };
        [edge, (x * 255 / 599) as u8, (y * 255 / 399) as u8]
    };
    let map = gpu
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
    let mut edit = current("portra-400");
    edit.adjust.light[0] = -1.0;
    edit.adjust.tones[3] = 1.0;
    edit.film.grain_colour = 0.25;
    edit.film.grain_size = 2.0;
    edit.film.stock_strength = 2.0;
    // A narrow film makes the inhibitor spread over several pixels.
    edit.film.negative_width = 4.0;
    edit.lens = Lens {
        aperture: 1.4,
        vignette: -2.0,
        glow: 0.4,
        haze: 0.12,
        softness: 1.0,
        warmth: 0.3,
        saturation: -0.3,
        ghosts: 1.0,
    };
    let mut full = gpu.upload(size, [0, 0], 2400, &flat(size, photo)).unwrap();
    full.gain = gain([0, 0]);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let light = gpu.prepare_lens_light(&mut encoder, &full, &edit.adjust, edit.film.film_model);
    gpu.queue.submit([encoder.finish()]);
    let expected = gpu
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
        let mut tile = gpu
            .upload(outer, [left, top], outer[0] * 4, &source)
            .unwrap();
        tile.gain = gain([left, top]);
        let region = [x - left, y - top, width, height];
        let actual = gpu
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
    let gpu = pollster::block_on(metal());
    let size = [64, 16];
    // White everywhere in the photo; the scene is four times brighter on the right.
    let white = flat(size, |_, _| [255; 3]);
    let map = gpu
        .upload_texture(
            size,
            256,
            &flat(size, |x, _| [if x < 32 { 0 } else { 255 }; 3]),
        )
        .unwrap();
    let to_map = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let ratios = [1.0, 1.0, 1.0, 4.0, 4.0, 4.0, 1.0, 1.0, 1.0];
    for grain in [0.0, 1e-3] {
        let render = |exposure: f32, film_exposure: f64, film_model: u32| {
            let mut edit = current("generic");
            edit.film.film_model = film_model;
            edit.film.grain = grain;
            edit.film.exposure = film_exposure;
            edit.adjust.light[0] = exposure;
            let mut image = gpu.upload(size, [0, 0], 256, &white).unwrap();
            image.gain = Some(GainMap::new(&map, to_map, ratios).unwrap());
            let rgb = gpu
                .read_rgb(&mut image, &edit, size, SEED, [0, 0, 64, 16], None)
                .unwrap();
            [rgb[(8 * 64 + 8) * 3 + 1], rgb[(8 * 64 + 56) * 3 + 1]]
        };
        assert_eq!(
            render(0.0, 0.0, 2),
            [255, 255],
            "the default keeps the photo"
        );
        let [plain, bright] = render(-1.0, 0.0, 2);
        assert!(plain.abs_diff(188) <= 1 && bright > 245, "{plain} {bright}");
        let [plain, bright] = render(-3.0, 0.0, 2);
        assert!(bright > plain + 50 && bright < 200, "{plain} {bright}");
        let [plain, bright] = render(0.0, -1.0, 2);
        assert!(bright > plain + 50, "film exposure: {plain} {bright}");
        let [plain, bright] = render(-1.0, 0.0, 1);
        assert_eq!(plain, bright, "0.19 edits ignore the gain map");
    }
}

#[test]
fn light_above_white_survives_until_the_film() {
    let gpu = pollster::block_on(metal());
    let size = [16, 16];
    let mut edit = current("generic");
    edit.film.grain = 0.0;
    edit.adjust.light[0] = 1.0;
    edit.film.exposure = -1.0;
    let render = |edit: &Edit| {
        let source = flat(size, |_, _| [230; 3]);
        let mut image = gpu.upload(size, [0, 0], 64, &source).unwrap();
        gpu.read_rgb(&mut image, edit, size, SEED, [0, 0, 16, 16], None)
            .unwrap()[0]
    };
    assert!(render(&edit).abs_diff(230) <= 1);
    edit.film.film_model = 1;
    assert!(render(&edit) < 200, "0.19 clips between the steps");
}

#[test]
fn haze_takes_its_light_from_the_scene() {
    let gpu = pollster::block_on(metal());
    let size = [64, 64];
    let render = |colour: [u8; 3], aperture: f32| {
        let source = flat(size, |x, _| if x < 48 { colour } else { [0; 3] });
        let mut edit = current("generic");
        edit.film.grain = 0.0;
        edit.lens.aperture = aperture;
        edit.lens.haze = 0.12;
        let mut image = gpu.upload(size, [0, 0], 256, &source).unwrap();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let light =
            gpu.prepare_lens_light(&mut encoder, &image, &edit.adjust, edit.film.film_model);
        gpu.queue.submit([encoder.finish()]);
        let rgb = gpu
            .read_rgb(&mut image, &edit, size, SEED, [56, 32, 1, 1], Some(&light))
            .unwrap();
        [rgb[0], rgb[1], rgb[2]]
    };
    let [bright, night] = [render([230; 3], 1.4)[0], render([40; 3], 1.4)[0]];
    assert!(bright > 40 && night < 10, "{bright} {night}");
    let [red, _, blue] = render([230, 120, 40], 1.4);
    assert!(red > blue + 10, "{red} {blue}");
    assert_eq!(render([230; 3], 5.6), [0; 3], "clean at f/5.6");
}

/// Renders the jobs listed in a JSON file, for scripts that compare or measure the film model.
///
/// Each job has `input` and `output` paths of raw RGB files, `size`, an `edit` and optionally
/// `gain`: the path of a raw RGB gain map, its size, and its nine ratios.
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
        /// An RGB gain map, its size, and the ratios that GainMap takes.
        gain: Option<(std::path::PathBuf, [u32; 2], [f32; 9])>,
    }
    let Some(jobs) = std::env::var_os("GRAINLEGIT_JOBS") else {
        return;
    };
    let jobs: Vec<Job> = serde_json::from_slice(&std::fs::read(jobs).unwrap()).unwrap();
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let gpu = Gpu::new(&adapter).await.unwrap();
        for job in jobs {
            let rgb = std::fs::read(&job.input).unwrap();
            let rgba: Vec<_> = rgb
                .chunks_exact(3)
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                .collect();
            let [width, height] = job.size;
            let mut image = gpu.upload(job.size, [0, 0], width * 4, &rgba).unwrap();
            if let Some((path, size, ratios)) = &job.gain {
                let rgb = std::fs::read(path).unwrap();
                let rgba: Vec<_> = rgb
                    .chunks_exact(3)
                    .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
                    .collect();
                let map = gpu.upload_texture(*size, size[0] * 4, &rgba).unwrap();
                let scale = [0, 1].map(|axis| size[axis] as f32 / job.size[axis] as f32);
                let to_map = [scale[0], 0.0, 0.0, 0.0, scale[1], 0.0, 0.0, 0.0, 1.0];
                image.gain = Some(GainMap::new(&map, to_map, *ratios).unwrap());
            }
            let edit = job.edit;
            let light = edit.needs_light().then(|| {
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                let light = gpu.prepare_lens_light(
                    &mut encoder,
                    &image,
                    &edit.adjust,
                    edit.film.film_model,
                );
                gpu.queue.submit([encoder.finish()]);
                light
            });
            let frame = job.frame.unwrap_or(job.size);
            let whole = [0, 0, width, height];
            let rgb = gpu
                .read_rgb(&mut image, &edit, frame, SEED, whole, light.as_ref())
                .unwrap();
            std::fs::write(&job.output, rgb).unwrap();
        }
    });
}
