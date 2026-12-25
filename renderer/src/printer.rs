//! Prints a negative on the GPU; see [crate::darkroom] for the physics.

use crate::darkroom::{self, DYE_NODES, Print};
use crate::emulsion::{self, PRINT_SEED_MASK};
use crate::enlarger;
use crate::gpu::{
    COLOR, Gpu, Kernel, LINEAR, Light, SIGNED, entry, sample, storage, uniform, write,
};
use crate::memo::Memo;
use crate::mill::{self, Recipe};
use crate::paper::PAPERS;
use crate::{cloth, hide};
use bytemuck::{Pod, Zeroable};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

/// Bindings that sheet.wgsl has, but early-sheet.wgsl does not.
const SHEET: u32 = 9;
const SPECTRA: u32 = 10;
const LAY: u32 = 11;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Spread {
    axis: [i32; 2],
    radius: i32,
    unused: i32,
}

/// Which sheets a print is for.
#[derive(Clone, Copy)]
enum Kind {
    /// Of film models before 6.
    Early,
    Solid,
    Threads,
}

/// The steps of a print.
struct Kernels {
    direct: Kernel,
    expose: Kernel,
    spread: Kernel,
    develop: Kernel,
    look: Kernel,
}

/// What the colours of a paper depend on: its number, whether it has chemistry, whether that is of
/// film model 4, and how much of its uneven coating the print shows.
type DyeKey = (u32, bool, bool, u32);

/// Longest side of a sheet that is not for the photo itself.
const SMALL: u32 = 512;

pub struct Printer {
    current: Kernels,
    /// For cloth and leather, once there is such a print.
    threads: OnceCell<Kernels>,
    /// For film models before 6, once there is such an edit.
    early: OnceCell<Kernels>,
    make: Kernel,
    /// For cloth and leather, once there is such a print.
    weave: OnceCell<Kernel>,
    tan: OnceCell<Kernel>,
    /// The last sheet. It stays the same while most sliders move.
    /// The last sheet of a photo, and that of a close-up or thumbnail beside it.
    sheets: [RefCell<Memo<(Recipe, wgpu::Extent3d), [Light; 2]>>; 2],
    /// The colours of each paper that was used so far.
    dyes: RefCell<BTreeMap<DyeKey, wgpu::TextureView>>,
    /// The table of [enlarger].
    spectra: OnceCell<wgpu::TextureView>,
}

impl Kernels {
    fn new(gpu: &Gpu, kind: Kind) -> Self {
        let source = match kind {
            Kind::Early => concat!(
                include_str!("shaders/print.wgsl"),
                include_str!("shaders/early-sheet.wgsl"),
                include_str!("shaders/solid.wgsl")
            ),
            Kind::Solid => concat!(
                include_str!("shaders/print.wgsl"),
                include_str!("shaders/sheet.wgsl"),
                include_str!("shaders/solid.wgsl")
            ),
            Kind::Threads => concat!(
                include_str!("shaders/print.wgsl"),
                include_str!("shaders/sheet.wgsl"),
                include_str!("shaders/threads.wgsl")
            ),
        };
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("print"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let kernel = |entry, bindings: &[_]| {
            // Only the current sheets have textures of their own, and only cloth has threads.
            let end = match kind {
                Kind::Early => SHEET,
                Kind::Solid => LAY,
                Kind::Threads => LAY + 1,
            };
            let own = |&(binding, _): &(u32, _)| binding < end;
            let bindings: Vec<_> = bindings.iter().copied().filter(own).collect();
            Kernel::new(gpu, &module, entry, &bindings)
        };
        let negative = (0, sample(false));
        let light = (1, sample(false));
        let info = (3, uniform(size_of::<darkroom::Params>(), false));
        let curves = (4, storage(true));
        let dyes = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        };
        let between = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let [dyes, between, spectra] = [(5, dyes), (6, between), (SPECTRA, dyes)];
        let sheet = (SHEET, sample(false));
        let lay = (LAY, sample(false));
        let output = (7, write(LINEAR));
        let rgb = (8, write(COLOR));
        Self {
            direct: kernel(
                "direct",
                &[
                    negative, info, curves, dyes, between, rgb, sheet, spectra, lay,
                ],
            ),
            expose: kernel("expose", &[negative, info, between, output, spectra]),
            spread: kernel(
                "spread",
                &[
                    light,
                    (3, uniform(size_of::<Spread>(), false)),
                    curves,
                    output,
                ],
            ),
            develop: kernel("develop", &[light, info, curves, output, sheet, lay]),
            look: kernel(
                "look",
                &[
                    negative,
                    light,
                    (2, sample(false)),
                    info,
                    dyes,
                    between,
                    rgb,
                    sheet,
                    lay,
                ],
            ),
        }
    }

    fn blur(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        mut light: Light,
        sigma: f64,
    ) -> Light {
        let weights = emulsion::optics(sigma, 1.0);
        let radius = weights.len() as i32 / 2;
        let weights = gpu.buffer(
            "paper scatter",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&weights),
        );
        for axis in [[1, 0], [0, 1]] {
            let info = gpu.params(&Spread {
                axis,
                radius,
                unused: 0,
            });
            let blurred = gpu.linear(extent);
            self.spread.run(
                gpu,
                encoder,
                extent,
                &[
                    entry(1, Resource::TextureView(&light)),
                    entry(3, info.as_entire_binding()),
                    entry(4, weights.as_entire_binding()),
                    entry(7, Resource::TextureView(&blurred)),
                ],
            );
            light = blurred;
        }
        light
    }
}

impl Printer {
    pub fn new(gpu: &Gpu) -> Self {
        let module = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("shaders/mill.wgsl"));
        let bindings = [
            (0, uniform(size_of::<mill::Params>(), false)),
            (1, write(LINEAR)),
        ];
        Self {
            current: Kernels::new(gpu, Kind::Solid),
            threads: OnceCell::new(),
            early: OnceCell::new(),
            make: Kernel::new(gpu, &module, "make", &bindings),
            weave: OnceCell::new(),
            tan: OnceCell::new(),
            sheets: Default::default(),
            dyes: RefCell::default(),
            spectra: OnceCell::new(),
        }
    }

    /// Makes the part of a sheet under an image, or finds it. The second plate is how its threads lie.
    fn sheet(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        recipe: Recipe,
    ) -> [Light; 2] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.sheets[usize::from(small)].borrow_mut();
        let key = (recipe, extent);
        if let Some(sheet) = last.find(&key) {
            return sheet.clone();
        }
        let sheet = gpu.linear(extent);
        let lay = self.make_sheet(gpu, encoder, extent, &recipe, &sheet);
        let plates = [sheet, lay];
        last.keep(key, plates.clone());
        plates
    }

    pub fn make_sheet(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        recipe: &Recipe,
        sheet: &wgpu::TextureView,
    ) -> Light {
        let kernel = |source: &'static str, entry, size| {
            let source = wgpu::ShaderSource::Wgsl(source.into());
            let label = Some(entry);
            let module = wgpu::ShaderModuleDescriptor { label, source };
            let module = gpu.device.create_shader_module(module);
            let bindings = [
                (0, uniform(size, false)),
                (1, write(LINEAR)),
                (2, write(SIGNED)),
            ];
            Kernel::new(gpu, &module, entry, &bindings)
        };
        let (make, info) = match recipe {
            Recipe::Paper(params) => (&self.make, gpu.params(params)),
            Recipe::Cloth(params) => {
                let source = concat!(
                    include_str!("shaders/random.wgsl"),
                    include_str!("shaders/cloth.wgsl")
                );
                let weave = || kernel(source, "weave", size_of::<cloth::Params>());
                (self.weave.get_or_init(weave), gpu.params(params))
            }
            Recipe::Hide(params) => {
                let source = concat!(
                    include_str!("shaders/random.wgsl"),
                    include_str!("shaders/hide.wgsl")
                );
                let tan = || kernel(source, "make", size_of::<hide::Params>());
                (self.tan.get_or_init(tan), gpu.params(params))
            }
        };
        let stained = !matches!(recipe, Recipe::Paper(_));
        // Paper has one colour, and its print does not look at this.
        let lay = gpu.signed(if stained { extent } else { Default::default() });
        let mut entries = vec![
            entry(0, info.as_entire_binding()),
            entry(1, Resource::TextureView(sheet)),
        ];
        if stained {
            entries.push(entry(2, Resource::TextureView(&lay)));
        }
        make.run(gpu, encoder, extent, &entries);
        lay
    }

    /// Prints a negative, given as density above its fog. `paper` is as in the settings, and
    /// `origin` the place of the image in its frame.
    #[allow(clippy::too_many_arguments)]
    pub fn print(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        origin: [u32; 2],
        seed: u64,
        negative: &Light,
        paper: u32,
        print: &Print,
        output: &wgpu::TextureView,
    ) {
        let seed = seed ^ PRINT_SEED_MASK;
        let mut params = print.params;
        params.origin = origin;
        params.seed = [seed as u32, (seed >> 32) as u32];
        let info = gpu.params(&params);
        let curves = gpu.table("paper curves", &print.curves);
        let mut papers = self.dyes.borrow_mut();
        let dyes = &*papers
            .entry((paper, print.process.is_some(), print.early, print.uneven))
            .or_insert_with(|| {
                let paper = &PAPERS[paper as usize - 1];
                let table = match print.process {
                    Some(process) => darkroom::iron_dyes(process, paper, print.early, print.uneven),
                    None => darkroom::dyes(paper),
                };
                colour_table(gpu, &table, DYE_NODES)
            });
        let sheet = print.sheet.map(|recipe| {
            let recipe = recipe.at(origin, params.seed);
            self.sheet(gpu, encoder, extent, recipe)
        });
        let kernels = if sheet.is_none() {
            self.early.get_or_init(|| Kernels::new(gpu, Kind::Early))
        } else if print.stained() {
            self.threads
                .get_or_init(|| Kernels::new(gpu, Kind::Threads))
        } else {
            &self.current
        };
        let spectra = self
            .spectra
            .get_or_init(|| colour_table(gpu, &enlarger::table(), enlarger::NODES));
        let spectra = sheet
            .as_ref()
            .map(|_| entry(SPECTRA, Resource::TextureView(spectra)));
        let sheet: Vec<_> = sheet
            .iter()
            .flat_map(|[sheet, lay]| {
                let lay = print.stained().then_some((LAY, lay));
                [Some((SHEET, sheet)), lay]
                    .into_iter()
                    .flatten()
                    .map(|(binding, plate)| entry(binding, Resource::TextureView(plate)))
            })
            .collect();
        let negative = entry(0, Resource::TextureView(negative));
        let info = entry(3, info.as_entire_binding());
        let curves = entry(4, curves.as_entire_binding());
        let dyes = entry(5, Resource::TextureView(dyes));
        let between = entry(6, Resource::Sampler(&gpu.smooth));
        let rgb = entry(8, Resource::TextureView(output));
        if print.spreads == [0.0; 2] {
            let mut entries = vec![negative, info, curves, dyes, between, rgb];
            entries.extend(sheet.into_iter().chain(spectra));
            kernels.direct.run(gpu, encoder, extent, &entries);
            return;
        }

        let [on_paper, in_paper] = print.spreads;
        let exposed = gpu.linear(extent);
        let target = entry(7, Resource::TextureView(&exposed));
        let mut entries = vec![negative.clone(), info.clone(), between.clone(), target];
        entries.extend(spectra);
        kernels.expose.run(gpu, encoder, extent, &entries);
        let exposed = kernels.blur(gpu, encoder, extent, exposed, on_paper);
        let passed = gpu.linear(extent);
        let light = entry(1, Resource::TextureView(&exposed));
        let target = entry(7, Resource::TextureView(&passed));
        let mut entries = vec![light, info.clone(), curves, target];
        entries.extend(sheet.clone());
        kernels.develop.run(gpu, encoder, extent, &entries);
        let scattered = kernels.blur(gpu, encoder, extent, passed.clone(), in_paper);
        let light = entry(1, Resource::TextureView(&passed));
        let scattered = entry(2, Resource::TextureView(&scattered));
        let mut entries = vec![negative, light, scattered, info, dyes, between, rgb];
        entries.extend(sheet);
        kernels.look.run(gpu, encoder, extent, &entries);
    }
}

/// A table of colours with as many nodes along each side.
fn colour_table(gpu: &Gpu, table: &[[f32; 4]], nodes: usize) -> wgpu::TextureView {
    let side = nodes as u32;
    let size = wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: side,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("paper dyes"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: LINEAR,
        usage: Usage::TEXTURE_BINDING | Usage::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let texels: Vec<u16> = table.iter().flatten().map(|&value| half(value)).collect();
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8 * side),
            rows_per_image: Some(side),
        },
        size,
    );
    texture.create_view(&Default::default())
}

/// A half float. Values too small for a normal one become zero.
fn half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    let magnitude = (bits & 0x7fff_ffff) + 0x1000;
    if magnitude < 0x3880_0000 {
        sign
    } else {
        sign | ((magnitude - 0x3800_0000) >> 13).min(0x7bff) as u16
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn half_floats() {
        for (value, bits) in [(1.0, 0x3c00), (-2.0, 0xc000), (0.5, 0x3800), (0.0, 0)] {
            assert_eq!(super::half(value), bits);
        }
        assert_eq!(super::half(1.0 / 3.0), 0x3555);
    }
}
