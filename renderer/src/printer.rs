//! Prints a negative on the GPU; see [crate::darkroom] for the physics.

use crate::cloth;
use crate::darkroom::{self, DYE_NODES, Print};
use crate::emulsion::{self, PRINT_SEED_MASK};
use crate::enlarger;
use crate::gpu::{
    COLOR, Compiler, Gpu, Kernel, LINEAR, Light, SIGNED, entry, sample, storage, uniform, write,
};
use crate::lamp;
use crate::memo::Memo;
use crate::mill::{self, Recipe};
use crate::mount::{self, Mounting};
use crate::paper::PAPERS;
use crate::tune::shader;
use bytemuck::{Pod, Zeroable};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

/// Bindings that sheet.wgsl has, but early-sheet.wgsl does not.
const SHEET: u32 = 9;
const SPECTRA: u32 = 10;
const LAY: u32 = 11;
/// From wear.wgsl, for sheets with a border or folds.
const STATE: u32 = 12;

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

/// What is around the picture.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// Nothing: the print is all picture.
    Flat,
    /// A sheet that is larger than its picture.
    Mounted,
    /// The same beside a lamp.
    Lit,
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

/// Kernels that not every print needs. Each is compiled when a print first asks for it, unless
/// [Printer::compile_ahead] was faster. If both want one at once, the second waits for the first.
#[derive(Default)]
struct Later {
    /// For cloth.
    threads: OnceLock<Kernels>,
    /// For film models before 6.
    early: OnceLock<Kernels>,
    /// The same as `current` of the printer and `threads`, for sheets that are larger than their
    /// picture.
    mounted: [OnceLock<Kernels>; 2],
    /// The same for sheets beside a lamp.
    lit: [OnceLock<Kernels>; 2],
    /// For everything until film model 8, and for limp cloth.
    wear: [OnceLock<Kernel>; 2],
    /// The same two, for the light of a lamp.
    shine: [OnceLock<Kernel>; 2],
    /// The same two, for making cloth.
    weave: [OnceLock<Kernel>; 2],
}

pub struct Printer {
    current: Kernels,
    later: Arc<Later>,
    /// The last worn sheets and their state, which stay the same while other sliders move: that of
    /// a photo, and that of a close-up beside it.
    worn: [RefCell<Memo<(Recipe, mount::Params, wgpu::Extent3d), [Light; 2]>>; 2],
    /// The same for their light beside a lamp.
    shone: [RefCell<Memo<(Recipe, mount::Params, lamp::Params, wgpu::Extent3d), [Light; 2]>>; 2],
    make: Kernel,
    /// The last sheet of a photo, and that of a close-up or thumbnail beside it. It stays the same
    /// while most sliders move.
    sheets: [RefCell<Memo<(Recipe, wgpu::Extent3d), [Light; 2]>>; 2],
    /// The colours of each paper that was used so far.
    dyes: RefCell<BTreeMap<DyeKey, wgpu::TextureView>>,
    /// The table of [enlarger].
    spectra: OnceCell<wgpu::TextureView>,
}

impl Kernels {
    fn new(compiler: &Compiler, kind: Kind, around: Around) -> Self {
        let source = match (kind, around) {
            (Kind::Solid, Around::Lit) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "solid.wgsl",
                "rough.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
            (Kind::Threads, Around::Lit) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "threads.wgsl",
                "rough.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
            (Kind::Solid, Around::Mounted) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "surface.wgsl",
                "solid.wgsl",
                "rough.wgsl",
                "mounted.wgsl",
                "table.wgsl"
            ),
            (Kind::Threads, Around::Mounted) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "surface.wgsl",
                "threads.wgsl",
                "rough.wgsl",
                "mounted.wgsl",
                "table.wgsl"
            ),
            (Kind::Early, _) => {
                shader!("print.wgsl", "early-sheet.wgsl", "solid.wgsl", "flat.wgsl")
            }
            (Kind::Solid, Around::Flat) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "surface.wgsl",
                "solid.wgsl",
                "flat.wgsl"
            ),
            (Kind::Threads, Around::Flat) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "surface.wgsl",
                "threads.wgsl",
                "flat.wgsl"
            ),
        };
        let module = compiler.device.create_shader_module(source);
        let kernel = |entry, bindings: &[_]| {
            // Only the current sheets have textures of their own, and only cloth has threads.
            let own = |&(binding, _): &(u32, _)| match binding {
                SHEET | SPECTRA => !matches!(kind, Kind::Early),
                LAY => matches!(kind, Kind::Threads),
                STATE => around != Around::Flat,
                _ => true,
            };
            let bindings: Vec<_> = bindings.iter().copied().filter(own).collect();
            Kernel::compile(compiler, &module, entry, &bindings)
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
        let state = (STATE, sample(false));
        let output = (7, write(LINEAR));
        let rgb = (8, write(COLOR));
        Self {
            direct: kernel(
                "direct",
                &[
                    negative, info, curves, dyes, between, rgb, sheet, spectra, lay, state,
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
            develop: kernel("develop", &[light, info, curves, output, sheet, lay, state]),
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
                    state,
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

impl Later {
    fn threads(&self, compiler: &Compiler) -> &Kernels {
        self.threads
            .get_or_init(|| Kernels::new(compiler, Kind::Threads, Around::Flat))
    }

    fn early(&self, compiler: &Compiler) -> &Kernels {
        self.early
            .get_or_init(|| Kernels::new(compiler, Kind::Early, Around::Flat))
    }

    fn mounted(&self, compiler: &Compiler, stained: bool, lit: bool) -> &Kernels {
        let kind = if stained { Kind::Threads } else { Kind::Solid };
        let (kernels, around) = if lit {
            (&self.lit, Around::Lit)
        } else {
            (&self.mounted, Around::Mounted)
        };
        kernels[usize::from(stained)].get_or_init(|| Kernels::new(compiler, kind, around))
    }

    fn shine(&self, compiler: &Compiler, limp: bool) -> &Kernel {
        self.shine[usize::from(limp)].get_or_init(|| {
            let source = if limp {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "limp.wgsl",
                    "wear.wgsl",
                    "lamp.wgsl"
                )
            } else {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "stiff.wgsl",
                    "wear.wgsl",
                    "lamp.wgsl"
                )
            };
            let module = compiler.device.create_shader_module(source);
            let bindings = [
                (0, uniform(size_of::<mount::Params>(), false)),
                (5, uniform(size_of::<lamp::Params>(), false)),
                (6, sample(false)),
                (7, sample(false)),
                (8, write(LINEAR)),
                (9, write(LINEAR)),
            ];
            Kernel::compile(compiler, &module, "shine", &bindings)
        })
    }

    fn wear(&self, compiler: &Compiler, limp: bool) -> &Kernel {
        self.wear[usize::from(limp)].get_or_init(|| {
            let source = if limp {
                shader!("random.wgsl", "rough.wgsl", "limp.wgsl", "wear.wgsl")
            } else {
                shader!("random.wgsl", "rough.wgsl", "stiff.wgsl", "wear.wgsl")
            };
            let module = compiler.device.create_shader_module(source);
            let bindings = [
                (0, uniform(size_of::<mount::Params>(), false)),
                (1, sample(false)),
                (2, sample(false)),
                (3, write(LINEAR)),
                (4, write(COLOR)),
            ];
            Kernel::compile(compiler, &module, "wear", &bindings)
        })
    }

    fn weave(&self, compiler: &Compiler, limp: bool) -> &Kernel {
        self.weave[usize::from(limp)].get_or_init(|| {
            let source = if limp {
                shader!("random.wgsl", "limp.wgsl", "cloth.wgsl")
            } else {
                shader!("random.wgsl", "stiff.wgsl", "cloth.wgsl")
            };
            let module = compiler.device.create_shader_module(source);
            let bindings = [
                (0, uniform(size_of::<cloth::Params>(), false)),
                (1, write(LINEAR)),
                (2, write(SIGNED)),
            ];
            Kernel::compile(compiler, &module, "weave", &bindings)
        })
    }
}

impl Printer {
    pub fn new(gpu: &Gpu) -> Self {
        let module = gpu.device.create_shader_module(shader!("mill.wgsl"));
        let bindings = [
            (0, uniform(size_of::<mill::Params>(), false)),
            (1, write(LINEAR)),
        ];
        Self {
            current: Kernels::new(&gpu.compiler, Kind::Solid, Around::Flat),
            later: Default::default(),
            worn: Default::default(),
            shone: Default::default(),
            make: Kernel::new(gpu, &module, "make", &bindings),
            sheets: Default::default(),
            dyes: RefCell::default(),
            spectra: OnceCell::new(),
        }
    }

    /// Compiles what the looks need on another thread, and keeps it for the next launch. Otherwise
    /// the first look with a border would hold everything up while its shaders compile.
    pub fn compile_ahead(&self, compiler: Compiler) {
        let later = self.later.clone();
        std::thread::spawn(move || {
            // Most looks are on paper, so it comes first. Older edits compile their own.
            later.wear(&compiler, false);
            later.shine(&compiler, false);
            later.mounted(&compiler, false, true);
            later.weave(&compiler, true);
            later.wear(&compiler, true);
            later.shine(&compiler, true);
            later.mounted(&compiler, true, true);
            // For close-ups of the sheet.
            later.threads(&compiler);
            // Without the file, the next launch only has to compile them again.
            let _ = compiler.save();
        });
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
        let (make, info) = match recipe {
            Recipe::Paper(params) => (&self.make, gpu.params(params)),
            Recipe::Cloth(params) => {
                let weave = self.later.weave(&gpu.compiler, params.limp());
                (weave, gpu.params(params))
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

    /// Bends and wears a sheet. The second plate says what is left of it.
    fn wear(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        params: &mount::Params,
        recipe: Recipe,
        [sheet, lay]: &[Light; 2],
    ) -> [Light; 2] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.worn[usize::from(small)].borrow_mut();
        let key = (recipe, *params, extent);
        if let Some(plates) = last.find(&key) {
            return plates.clone();
        }
        let wear = self.later.wear(&gpu.compiler, params.limp());
        let info = gpu.params(params);
        let [worn, state] = [gpu.linear(extent), gpu.color(extent)];
        let entries = [
            entry(0, info.as_entire_binding()),
            entry(1, Resource::TextureView(sheet)),
            entry(2, Resource::TextureView(lay)),
            entry(3, Resource::TextureView(&worn)),
            entry(4, Resource::TextureView(&state)),
        ];
        wear.run(gpu, encoder, extent, &entries);
        gpu.mark(encoder, "wear");
        let plates = [worn, state];
        last.keep(key, plates.clone());
        plates
    }

    /// Lights a worn sheet. The plates say what that does to the picture; see lamp.wgsl.
    #[allow(clippy::too_many_arguments)]
    fn shine(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        params: &mount::Params,
        recipe: Recipe,
        lamp: &lamp::Params,
        [worn, state]: [Light; 2],
    ) -> [Light; 2] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.shone[usize::from(small)].borrow_mut();
        let key = (recipe, *params, *lamp, extent);
        if let Some(plates) = last.find(&key) {
            return plates.clone();
        }
        let shine = self.later.shine(&gpu.compiler, params.limp());
        let [info, lamp] = [gpu.params(params), gpu.params(lamp)];
        let plates = [gpu.linear(extent), gpu.linear(extent)];
        let [scaled, added] = &plates;
        let entries = [
            entry(0, info.as_entire_binding()),
            entry(5, lamp.as_entire_binding()),
            entry(6, Resource::TextureView(&worn)),
            entry(7, Resource::TextureView(&state)),
            entry(8, Resource::TextureView(scaled)),
            entry(9, Resource::TextureView(added)),
        ];
        shine.run(gpu, encoder, extent, &entries);
        gpu.mark(encoder, "lamp");
        last.keep(key, plates.clone());
        plates
    }

    /// Prints a negative, given as density above its fog. `paper` is as in the settings, and
    /// `origin` the place of the image in its frame. With a mounting, `extent` is that of its region.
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
        mounting: Option<&Mounting>,
        output: &wgpu::TextureView,
    ) {
        let seed = seed ^ PRINT_SEED_MASK;
        let mut params = print.params;
        params.origin = origin;
        params.seed = [seed as u32, (seed >> 32) as u32];
        if let Some(mounting) = mounting {
            mounting.print(&mut params, origin);
        }
        let info = gpu.params(&params);
        let curves = gpu.table("paper curves", &print.curves);
        let mut papers = self.dyes.borrow_mut();
        let dyes = &*papers
            .entry((paper, print.iron, print.early, print.uneven))
            .or_insert_with(|| {
                let paper = &PAPERS[paper as usize - 1];
                let table = if print.iron {
                    darkroom::iron_dyes(paper, print.early, print.uneven)
                } else {
                    darkroom::dyes(paper)
                };
                colour_table(gpu, &table, DYE_NODES)
            });
        let sheet = print.sheet.map(|recipe| {
            let recipe = recipe.at(params.origin, params.seed);
            (recipe, self.sheet(gpu, encoder, extent, recipe))
        });
        let (sheet, state) = match (sheet, mounting) {
            (Some((recipe, made)), Some(mounting)) => {
                let [worn, state] =
                    self.wear(gpu, encoder, extent, &mounting.params, recipe, &made);
                let [_, lay] = made;
                let [sheet, state] = match mounting.lamp {
                    Some(lamp) => {
                        let lamp = lamp.on(&params);
                        self.shine(
                            gpu,
                            encoder,
                            extent,
                            &mounting.params,
                            recipe,
                            &lamp,
                            [worn, state],
                        )
                    }
                    None => [worn, state],
                };
                (Some([sheet, lay]), Some(state))
            }
            (sheet, _) => (sheet.map(|(_, made)| made), None),
        };
        let state = state
            .as_ref()
            .map(|state| entry(STATE, Resource::TextureView(state)));
        let compiler = &gpu.compiler;
        let kernels = if sheet.is_none() {
            self.later.early(compiler)
        } else if let Some(mounting) = mounting {
            self.later
                .mounted(compiler, print.stained(), mounting.lamp.is_some())
        } else if print.stained() {
            self.later.threads(compiler)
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
            entries.extend(sheet.into_iter().chain(spectra).chain(state));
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
        entries.extend(sheet.clone().into_iter().chain(state.clone()));
        kernels.develop.run(gpu, encoder, extent, &entries);
        let scattered = kernels.blur(gpu, encoder, extent, passed.clone(), in_paper);
        let light = entry(1, Resource::TextureView(&passed));
        let scattered = entry(2, Resource::TextureView(&scattered));
        let mut entries = vec![negative, light, scattered, info, dyes, between, rgb];
        entries.extend(sheet.into_iter().chain(state));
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
