//! Draws a scene's shapes and labels over the photo, and blurs the photo behind the glass.

use crate::gallery::{PICTURE_EDGE, PICTURES};
use crate::photo::PREVIEW_EDGE;
use crate::scene::{Item, Paint, Rect, Scene};
use crate::selection::Mask;
use crate::text::Atlas;
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt as _;

/// The blurred photo is this much smaller than the screen.
const REDUCTION: u32 = 4;
const BLUR_DP: f32 = 7.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Quad {
    rect: [f32; 4],
    color: [f32; 4],
    clip: [f32; 4],
    /// The place in the atlas, the ends of a line, or the used share of a thumbnail and its layer.
    data: [f32; 4],
    radius: f32,
    clip_radius: f32,
    /// Of a ring or line.
    stroke: f32,
    kind: u32,
}

const FILL: u32 = 0;
const GLASS: u32 = 1;
const GLYPH: u32 = 2;
const PHOTO: u32 = 3;
const RING: u32 = 4;
const LINE: u32 = 5;
const THUMBNAIL: u32 = 6;
const PICTURE: u32 = 7;
const PAGE: u32 = 8;
const MASK: u32 = 9;
const WAVES: u32 = 10;

/// Longest side of a thumbnail, and how many there can be.
pub const THUMBNAIL_EDGE: u32 = 512;
const THUMBNAILS: u32 = 16;
/// Photos that can wait beside the open one.
pub const PAGES: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Blur {
    step: [f32; 2],
    sigma: f32,
    radius: i32,
}

struct Targets {
    size: [u32; 2],
    density: f32,
    photo: wgpu::TextureView,
    across: wgpu::TextureView,
    blurred: wgpu::TextureView,
    blur_across: wgpu::BindGroup,
    blur_down: wgpu::BindGroup,
    ui: wgpu::BindGroup,
    /// For drawing into `photo`.
    page: wgpu::BindGroup,
}

pub struct Painter {
    format: wgpu::TextureFormat,
    quads: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    filtering: wgpu::Sampler,
    atlas: Atlas,
    thumbnails: wgpu::Texture,
    pictures: wgpu::Texture,
    pages: wgpu::Texture,
    mask: wgpu::Texture,
    /// The version of the mask in the texture.
    masked: u64,
    /// The thumbnails that have a picture.
    ready: [bool; THUMBNAILS as usize],
    targets: Option<Targets>,
}

/// The visible part of every glass surface.
pub fn glass(scene: &Scene) -> Vec<Rect> {
    let items = scene.items.iter();
    items
        .filter(|item| item.paint == Paint::Glass)
        .map(|item| item.rect.intersect(item.clip.0))
        .filter(|rect| rect.width > 0.0 && rect.height > 0.0)
        .collect()
}

impl Painter {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let pipeline = |label, source, vertex, fragment, buffers: &[_], blend, topology| {
            let shader = device.create_shader_module(source);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x3, 5 => Uint32
        ];
        let quads = pipeline(
            "ui",
            wgpu::include_wgsl!("ui.wgsl"),
            "quad",
            "shade",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Quad>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let blur = pipeline(
            "glass blur",
            wgpu::include_wgsl!("blur.wgsl"),
            "triangle",
            "spread",
            &[],
            None,
            wgpu::PrimitiveTopology::TriangleList,
        );
        let layers = |label, edge, count| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: count,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        Self {
            format,
            quads,
            blur,
            filtering: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            atlas: Atlas::new(device),
            thumbnails: layers("thumbnails", THUMBNAIL_EDGE, THUMBNAILS),
            pictures: layers("gallery", PICTURE_EDGE, PICTURES),
            pages: layers("pages", PREVIEW_EDGE, PAGES),
            mask: mask_texture(device, [1, 1]),
            masked: 0,
            ready: [false; THUMBNAILS as usize],
            targets: None,
        }
    }

    /// Takes over a new mask. Returns whether the backdrop has to be drawn again.
    pub fn set_mask(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mask: &Mask) -> bool {
        if self.masked == mask.version {
            return false;
        }
        self.masked = mask.version;
        let [width, height] = mask.extent;
        let resized = [self.mask.width(), self.mask.height()] != mask.extent;
        if resized {
            self.mask = mask_texture(device, mask.extent);
            // They hold on to the old one.
            self.targets = None;
        }
        queue.write_texture(
            self.mask.as_image_copy(),
            &mask.coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        resized
    }

    fn resize(&mut self, device: &wgpu::Device, size: [u32; 2], density: f32) {
        if self
            .targets
            .as_ref()
            .is_some_and(|targets| targets.size == size && targets.density == density)
        {
            return;
        }
        let target = |label, [width, height]: [u32; 2]| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let small = size.map(|v| v.div_ceil(REDUCTION));
        let photo = target("developed photo", size);
        let across = target("blur across", small);
        let blurred = target("blurred photo", small);
        let uniform = |bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ui parameters"),
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        let bind = |layout, uniform: &wgpu::Buffer, views: &[&wgpu::TextureView]| {
            let mut entries = vec![uniform.as_entire_binding()];
            entries.extend(views.iter().map(|v| wgpu::BindingResource::TextureView(v)));
            entries.push(wgpu::BindingResource::Sampler(&self.filtering));
            let entries: Vec<_> = (0..)
                .zip(entries)
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ui"),
                layout: &layout,
                entries: &entries,
            })
        };
        let blur = |axis: usize, pixels: f32, source| {
            let sigma = BLUR_DP * density / pixels;
            let mut step = [0.0; 2];
            step[axis] = pixels / size[axis] as f32;
            let blur = uniform(bytemuck::bytes_of(&Blur {
                step,
                sigma,
                radius: (2.5 * sigma).ceil() as i32,
            }));
            bind(self.blur.get_bind_group_layout(0), &blur, &[source])
        };
        // The first direction reads the full size, two pixels at a time through the filter.
        let blur_across = blur(0, 2.0, &photo);
        let blur_down = blur(1, REDUCTION as f32, &across);
        let screen = [size[0] as f32, size[1] as f32, density, 0.0];
        let thumbnails = self.thumbnails.create_view(&Default::default());
        let pictures = self.pictures.create_view(&Default::default());
        let pages = self.pages.create_view(&Default::default());
        let mask = self.mask.create_view(&Default::default());
        let screen = uniform(bytemuck::bytes_of(&screen));
        let atlas = self.atlas.view();
        let ui = |photo| {
            bind(
                self.quads.get_bind_group_layout(0),
                &screen,
                &[
                    photo,
                    &blurred,
                    &atlas,
                    &thumbnails,
                    &pictures,
                    &pages,
                    &mask,
                ],
            )
        };
        // A pass cannot read the texture that it draws into, so the page gets another one.
        let (ui, page) = (ui(&photo), ui(&across));
        self.targets = Some(Targets {
            size,
            density,
            photo,
            across,
            blurred,
            blur_across,
            blur_down,
            ui,
            page,
        });
    }

    pub fn forget_thumbnails(&mut self) {
        self.ready.fill(false);
    }

    /// Fills the corner of a layer with an RGB picture.
    pub fn set_thumbnail(
        &mut self,
        queue: &wgpu::Queue,
        layer: u32,
        [width, height]: [u32; 2],
        rgb: &[u8],
    ) {
        write_layer(
            queue,
            &self.thumbnails,
            layer,
            [width, height],
            &opaque(rgb),
        );
        self.ready[layer as usize] = true;
    }

    /// Fills the corner of a layer with a photo that waits beside the open one.
    pub fn set_page(&mut self, queue: &wgpu::Queue, layer: u32, extent: [u32; 2], rgb: &[u8]) {
        write_layer(queue, &self.pages, layer, extent, &opaque(rgb));
    }

    /// Fills a layer of the gallery with an RGBA picture.
    pub fn set_picture(&mut self, queue: &wgpu::Queue, layer: u32, rgba: &[u8]) {
        write_layer(queue, &self.pictures, layer, [PICTURE_EDGE; 2], rgba);
    }

    /// Lets `draw` fill the photo behind the UI, then blurs the part of it behind the glass.
    pub fn backdrop(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        draw: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView),
    ) {
        self.resize(device, scene.view.viewport, scene.density);
        let page = scene.page.as_ref().map(|items| {
            let mut quads = Vec::new();
            self.quads(queue, items, &mut quads);
            quads
        });
        let mut beside = Vec::new();
        self.quads(queue, &scene.beside, &mut beside);
        let targets = self.targets.as_ref().expect("resized");
        match page {
            Some(quads) => {
                let pass = begin(encoder, "page", &targets.photo, CLEAR);
                self.draw(device, pass, &targets.page, &quads);
            }
            None => draw(encoder, &targets.photo),
        }
        if !beside.is_empty() {
            let pass = begin(encoder, "beside", &targets.photo, wgpu::LoadOp::Load);
            self.draw(device, pass, &targets.page, &beside);
        }
        let glass = glass(scene);
        let reach = (2.5 * BLUR_DP * scene.density).ceil() + REDUCTION as f32;
        // The first direction also covers the rows that the second one reads.
        for (target, bindings, reach) in [
            (&targets.across, &targets.blur_across, reach),
            (&targets.blurred, &targets.blur_down, 3.0 * REDUCTION as f32),
        ] {
            let mut pass = begin(encoder, "glass blur", target, CLEAR);
            pass.set_pipeline(&self.blur);
            pass.set_bind_group(0, bindings, &[]);
            for rect in &glass {
                let axis = |start: f32, end: f32, reach: f32, size: u32| {
                    let small = size.div_ceil(REDUCTION);
                    let start = ((start - reach).max(0.0) as u32 / REDUCTION).min(small);
                    let end = ((end + reach).max(0.0) as u32)
                        .div_ceil(REDUCTION)
                        .min(small);
                    (start, end.saturating_sub(start))
                };
                let margin = 3.0 * REDUCTION as f32;
                let (x, width) = axis(rect.x, rect.right(), margin, targets.size[0]);
                let (y, height) = axis(rect.y, rect.bottom(), reach, targets.size[1]);
                if width > 0 && height > 0 {
                    pass.set_scissor_rect(x, y, width, height);
                    pass.draw(0..3, 0..1);
                }
            }
        }
    }

    /// Draws the last backdrop and the UI over it.
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        target: &wgpu::TextureView,
    ) {
        let [width, height] = scene.view.viewport.map(|v| v as f32);
        let screen = [0.0, 0.0, width, height];
        let mut quads = vec![Quad {
            rect: screen,
            color: [1.0; 4],
            clip: screen,
            data: [0.0; 4],
            radius: 0.0,
            clip_radius: 0.0,
            stroke: 0.0,
            kind: PHOTO,
        }];
        self.quads(queue, &scene.items, &mut quads);
        if let Some(targets) = &self.targets {
            let pass = begin(encoder, "ui", target, CLEAR);
            self.draw(device, pass, &targets.ui, &quads);
        }
    }

    fn quads(&mut self, queue: &wgpu::Queue, items: &[Item], quads: &mut Vec<Quad>) {
        let list = |r: Rect| [r.x, r.y, r.width, r.height];
        for item in items {
            let mut quad = Quad {
                rect: list(item.rect),
                color: item.color,
                clip: list(item.clip.0),
                data: [0.0; 4],
                radius: item.radius,
                clip_radius: item.clip.1,
                stroke: 0.0,
                kind: FILL,
            };
            match &item.paint {
                Paint::Fill => {}
                Paint::Glass => quad.kind = GLASS,
                Paint::Ring(stroke) => {
                    quad.kind = RING;
                    quad.stroke = *stroke;
                }
                Paint::Line(ends, stroke) => {
                    let [ax, ay, bx, by] = *ends;
                    let reach = stroke / 2.0 + 1.0;
                    quad.rect = [
                        ax.min(bx) - reach,
                        ay.min(by) - reach,
                        (ax - bx).abs() + 2.0 * reach,
                        (ay - by).abs() + 2.0 * reach,
                    ];
                    quad.kind = LINE;
                    quad.data = *ends;
                    quad.stroke = *stroke;
                }
                Paint::Thumbnail(layer, [u, v]) => {
                    if !self.ready[*layer as usize] {
                        continue;
                    }
                    quad.kind = THUMBNAIL;
                    quad.data = [*u, *v, *layer as f32, 0.0];
                }
                Paint::Page(layer, [u, v]) => {
                    quad.kind = PAGE;
                    quad.data = [*u, *v, *layer as f32, 0.0];
                }
                Paint::Picture(layer) => {
                    quad.kind = PICTURE;
                    quad.data[2] = *layer as f32;
                }
                Paint::Mask => quad.kind = MASK,
                Paint::Waves { phase, masked } => {
                    quad.kind = WAVES;
                    quad.data = [*phase, f32::from(u8::from(*masked)), 0.0, 0.0];
                }
                Paint::Text { text, size, bold } => {
                    let start = [item.rect.x, item.rect.y];
                    self.atlas
                        .lay_out(queue, text, start, *size, *bold, |place, cell| {
                            quads.push(Quad {
                                rect: list(place),
                                data: [cell.x, cell.y, 0.0, 0.0],
                                kind: GLYPH,
                                ..quad
                            });
                        });
                    continue;
                }
            }
            quads.push(quad);
        }
    }

    fn draw(
        &self,
        device: &wgpu::Device,
        mut pass: wgpu::RenderPass,
        bindings: &wgpu::BindGroup,
        quads: &[Quad],
    ) {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ui quads"),
            contents: bytemuck::cast_slice(quads),
            usage: wgpu::BufferUsages::VERTEX,
        });
        pass.set_pipeline(&self.quads);
        pass.set_bind_group(0, bindings, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4, 0..quads.len() as u32);
    }
}

fn mask_texture(device: &wgpu::Device, [width, height]: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mask"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn opaque(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3)
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect()
}

fn write_layer(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
    [width, height]: [u32; 2],
    rgba: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            ..texture.as_image_copy()
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// Everything visible is drawn, and a clear spares the GPU from loading old pixels.
const CLEAR: wgpu::LoadOp<wgpu::Color> = wgpu::LoadOp::Clear(wgpu::Color::BLACK);

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}
