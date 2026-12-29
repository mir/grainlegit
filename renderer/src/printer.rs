//! Prints a negative on the GPU; see [crate::darkroom] for the physics.

use crate::age::{self, Age, History};
use crate::cloth;
use crate::darkroom::{self, DYE_NODES, Print};
use crate::emulsion::{self, PRINT_SEED_MASK};
use crate::enlarger;
use crate::gpu::{
    COLOR, Compiler, Gpu, Kernel, LINEAR, Light, SIGNED, entry, sample, storage, uniform, write,
};
use crate::lamp;
use crate::layers;
use crate::memo::Memo;
use crate::mill::{self, Recipe};
use crate::mount::{self, Mounting};
use crate::paper::PAPERS;
use crate::parts::{self, Chosen, Made};
use crate::shifts::{self, Shifts};
use crate::tune::shader;
use bytemuck::{Pod, Zeroable};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

/// The sheet, the light of the enlarger, and for cloth how its threads lie.
const SHEET: u32 = 9;
const SPECTRA: u32 = 10;
const LAY: u32 = 11;
/// From lamp.wgsl.
const STATE: u32 = 12;
/// From age.wgsl: what is left of the picture and of the surface.
const YEARS: u32 = 13;
const SKIN: u32 = 14;
/// From shift.wgsl. Every step that looks up places has it there.
const SHIFTS: u32 = 15;
/// From lamp.wgsl: how dark the shadow of the sheet is.
const SHADE: u32 = 16;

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
    Solid,
    Threads,
    /// Solid, and no longer new.
    Aged,
    /// The same with threads.
    Faded,
}

/// What is around the picture.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// Nothing: the print is all picture.
    Flat,
    /// The sheet that it is on lies beside a lamp, perhaps with a border.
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

/// What the colours of a paper depend on: its number, whether it has chemistry, and how much of its
/// uneven coating the print shows.
type DyeKey = (u32, bool, u32);

/// What the light on a sheet and its layers depend on.
type SceneKey = (
    Recipe,
    mount::Params,
    Option<Age>,
    lamp::Params,
    Chosen,
    wgpu::Extent3d,
    u64,
);

/// Which sheet and layers a shader for the light is for: whether the sheet is limp or got old.
type SceneKind = (bool, bool, Made);

/// A plate of [shifts], and its version, which is 0 for a print that nothing moves.
type Moved = (Light, u64);

/// A [History] on the GPU.
struct Record {
    fields: wgpu::TextureView,
    pieces: wgpu::TextureView,
    cracks: wgpu::Buffer,
    cells: wgpu::Buffer,
}

/// Kernels that are put together from parts, each compiled when a print first asks for it. Others can
/// be compiled at the same time.
struct Variants<K, V>(Mutex<Vec<(K, Arc<OnceLock<V>>)>>);

impl<K, V> Default for Variants<K, V> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: PartialEq, V> Variants<K, V> {
    fn get(&self, kind: K, compile: impl FnOnce() -> V) -> Arc<OnceLock<V>> {
        let mut kernels = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let place = kernels.iter().position(|(own, _)| *own == kind);
        let place = place.unwrap_or_else(|| {
            kernels.push((kind, Arc::default()));
            kernels.len() - 1
        });
        let kernel = kernels[place].1.clone();
        drop(kernels);
        kernel.get_or_init(compile);
        kernel
    }
}

/// Longest side of a sheet that is not for the photo itself.
const SMALL: u32 = 512;

/// Kernels that not every print needs. Each is compiled when a print first asks for it, unless
/// [Printer::compile_ahead] was faster. If both want one at once, the second waits for the first.
#[derive(Default)]
struct Later {
    /// For cloth.
    threads: OnceLock<Kernels>,
    /// For sheets beside a lamp: paper, cloth, and both when they got old.
    lit: [OnceLock<Kernels>; 4],
    wear: [OnceLock<Kernel>; 2],
    /// For paper and for cloth that got old.
    age: [OnceLock<Kernel>; 2],
    /// The layers of a scene around a sheet.
    shine: Variants<SceneKind, Kernel>,
    /// What moves a print: the soft parts, and all of it.
    shift: Variants<Made, [Kernel; 2]>,
    /// For making cloth.
    weave: OnceLock<Kernel>,
}

pub struct Printer {
    current: Kernels,
    later: Arc<Later>,
    /// The last worn sheets and their state, which stay the same while other sliders move: that of
    /// a photo, and that of a close-up beside it.
    worn: [RefCell<Memo<(Recipe, mount::Params, wgpu::Extent3d, u64), [Light; 2]>>; 2],
    /// The last history of a sheet, which stays the same while its age moves.
    history: RefCell<Memo<age::Key, Record>>,
    /// The same as `worn` for sheets that got old: the sheet and its state, and what is left of its
    /// picture and of its surface.
    aged: [RefCell<Memo<(Recipe, mount::Params, Age, wgpu::Extent3d, u64), [Light; 4]>>; 2],
    /// The same for their light beside a lamp.
    shone: [RefCell<Memo<SceneKey, [Light; 3]>>; 2],
    make: Kernel,
    /// The last sheet of a photo, and that of a close-up or thumbnail beside it. It stays the same
    /// while most sliders move.
    sheets: [RefCell<Memo<(Recipe, wgpu::Extent3d, u64), [Light; 2]>>; 2],
    /// The last way that a print moved, and that of a close-up. It stays the same until something
    /// that moves it changes.
    shifted: [RefCell<Memo<(Shifts, wgpu::Extent3d), Light>>; 2],
    /// The same for all prints that nothing moves or wrinkles: one empty pixel.
    still: OnceCell<Light>,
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
                "shifted.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
            (Kind::Threads, Around::Lit) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "threads.wgsl",
                "fast.wgsl",
                "rough.wgsl",
                "shifted.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
            (Kind::Aged, _) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "aged.wgsl",
                "rough.wgsl",
                "shifted.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
            (Kind::Faded, _) => shader!(
                "print.wgsl",
                "sheet.wgsl",
                "threads.wgsl",
                "faded.wgsl",
                "rough.wgsl",
                "shifted.wgsl",
                "mounted.wgsl",
                "lit.wgsl"
            ),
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
                "fast.wgsl",
                "flat.wgsl"
            ),
        };
        let module = compiler.device.create_shader_module(source);
        let kernel = |entry, bindings: &[_]| {
            // Only cloth has threads.
            let own = |&(binding, _): &(u32, _)| match binding {
                LAY => matches!(kind, Kind::Threads | Kind::Faded),
                STATE | SHIFTS | SHADE => around != Around::Flat,
                YEARS | SKIN => matches!(kind, Kind::Aged | Kind::Faded),
                _ => true,
            };
            let bindings: Vec<_> = bindings.iter().copied().filter(own).collect();
            Kernel::compile(compiler, &module, entry, &bindings)
        };
        // Between its pixels, if something moved the print.
        let negative = (0, sample(around != Around::Flat));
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
        let shifts = (SHIFTS, sample(false));
        let shade = (SHADE, sample(false));
        let [years, skin] = [YEARS, SKIN].map(|binding| (binding, sample(false)));
        let output = (7, write(LINEAR));
        let rgb = (8, write(COLOR));
        Self {
            direct: kernel(
                "direct",
                &[
                    negative, info, curves, dyes, between, rgb, sheet, spectra, lay, state, years,
                    skin, shifts, shade,
                ],
            ),
            expose: kernel(
                "expose",
                &[negative, info, between, output, spectra, shifts],
            ),
            spread: kernel(
                "spread",
                &[
                    light,
                    (3, uniform(size_of::<Spread>(), false)),
                    curves,
                    output,
                ],
            ),
            develop: kernel(
                "develop",
                &[light, info, curves, output, sheet, lay, state, years, skin],
            ),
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
                    years,
                    skin,
                    shifts,
                    shade,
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

    fn lit(&self, compiler: &Compiler, kind: Kind) -> &Kernels {
        self.lit[kind as usize].get_or_init(|| Kernels::new(compiler, kind, Around::Lit))
    }

    fn shine(&self, compiler: &Compiler, kind: SceneKind) -> Arc<OnceLock<Kernel>> {
        let (limp, old, made) = kind.clone();
        self.shine.get(kind, || {
            let mut parts = if limp {
                crate::tune::parts!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "limp.wgsl",
                    "wear.wgsl",
                    "lamp.wgsl"
                )
            } else {
                crate::tune::parts!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "stiff.wgsl",
                    "wear.wgsl",
                    "lamp.wgsl"
                )
            }
            .to_vec();
            parts.extend(if old {
                crate::tune::parts!("uneven.wgsl")
            } else {
                crate::tune::parts!("even.wgsl")
            });
            parts.extend(layers::shaders(&made));
            let source = crate::tune::module(&parts);
            let module = compiler.device.create_shader_module(source);
            let mut bindings = vec![
                (0, uniform(size_of::<mount::Params>(), false)),
                (5, uniform(size_of::<lamp::Params>(), false)),
                (6, sample(false)),
                (7, sample(false)),
                (8, write(LINEAR)),
                (9, write(LINEAR)),
                (11, write(COLOR)),
                (SHIFTS, sample(false)),
            ];
            if old {
                bindings.push((10, sample(false)));
            }
            bindings.extend(
                parts::bindings(&made).map(|(binding, size)| (binding, uniform(size, false))),
            );
            Kernel::compile(compiler, &module, "shine", &bindings)
        })
    }

    fn shift(&self, compiler: &Compiler, made: Made) -> Arc<OnceLock<[Kernel; 2]>> {
        self.shift.get(made.clone(), || {
            let mut files = crate::tune::parts!(
                "random.wgsl",
                "rough.wgsl",
                "askew.wgsl",
                "moved.wgsl",
                "shift.wgsl"
            )
            .to_vec();
            files.extend(shifts::shaders(&made));
            let source = crate::tune::module(&files);
            let module = compiler.device.create_shader_module(source);
            let numbers =
                parts::bindings(&made).map(|(binding, size)| (binding, uniform(size, false)));
            let mut bindings = vec![(0, uniform(shifts::PARAMS, false)), (1, write(LINEAR))];
            bindings.extend(numbers);
            let bend = Kernel::compile(compiler, &module, "bend", &bindings);
            bindings.push((2, sample(false)));
            [bend, Kernel::compile(compiler, &module, "shift", &bindings)]
        })
    }

    fn wear(&self, compiler: &Compiler, limp: bool) -> &Kernel {
        self.wear[usize::from(limp)].get_or_init(|| {
            let source = if limp {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "limp.wgsl",
                    "wear.wgsl"
                )
            } else {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "stiff.wgsl",
                    "wear.wgsl"
                )
            };
            let module = compiler.device.create_shader_module(source);
            let bindings = [
                (0, uniform(size_of::<mount::Params>(), false)),
                (1, sample(false)),
                (2, sample(false)),
                (3, write(LINEAR)),
                (4, write(COLOR)),
                (SHIFTS, sample(false)),
            ];
            Kernel::compile(compiler, &module, "wear", &bindings)
        })
    }

    fn age(&self, compiler: &Compiler, limp: bool) -> &Kernel {
        self.age[usize::from(limp)].get_or_init(|| {
            let source = if limp {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "limp.wgsl",
                    "wear.wgsl",
                    "years.wgsl",
                    "weather.wgsl"
                )
            } else {
                shader!(
                    "random.wgsl",
                    "rough.wgsl",
                    "askew.wgsl",
                    "moved.wgsl",
                    "folds.wgsl",
                    "shifted.wgsl",
                    "stiff.wgsl",
                    "wear.wgsl",
                    "years.wgsl",
                    "age.wgsl"
                )
            };
            let module = compiler.device.create_shader_module(source);
            let mut bindings = vec![
                (0, uniform(size_of::<mount::Params>(), false)),
                (1, sample(false)),
                (5, uniform(size_of::<age::Params>(), false)),
                (6, sample(false)),
                (7, sample(false)),
                (8, sample(false)),
                (12, write(LINEAR)),
                (13, write(LINEAR)),
                (14, write(COLOR)),
                (SHIFTS, sample(false)),
            ];
            bindings.extend(if limp {
                [(2, sample(false)), (4, write(COLOR))].to_vec()
            } else {
                [(9, sample(false)), (10, storage(true)), (11, storage(true))].to_vec()
            });
            Kernel::compile(compiler, &module, "grow_old", &bindings)
        })
    }

    fn weave(&self, compiler: &Compiler) -> &Kernel {
        self.weave.get_or_init(|| {
            let source = shader!("random.wgsl", "shifted.wgsl", "cloth.wgsl");
            let module = compiler.device.create_shader_module(source);
            let bindings = [
                (0, uniform(size_of::<cloth::Params>(), false)),
                (1, write(LINEAR)),
                (2, write(SIGNED)),
                (SHIFTS, sample(false)),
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
            history: Default::default(),
            aged: Default::default(),
            shone: Default::default(),
            make: Kernel::new(gpu, &module, "make", &bindings),
            sheets: Default::default(),
            shifted: Default::default(),
            still: OnceCell::new(),
            dyes: RefCell::default(),
            spectra: OnceCell::new(),
        }
    }

    /// Compiles what the looks need on another thread, and keeps it for the next launch. Otherwise
    /// the first look with a border would hold everything up while its shaders compile.
    pub fn compile_ahead(&self, compiler: Compiler) {
        let later = self.later.clone();
        std::thread::spawn(move || {
            // Most looks are on paper, so it comes first.
            later.wear(&compiler, false);
            later.shine(&compiler, (false, false, layers::usual()));
            later.lit(&compiler, Kind::Solid);
            let [cloth, paper, both] = shifts::usual();
            later.shift(&compiler, paper);
            later.shift(&compiler, cloth);
            later.weave(&compiler);
            later.wear(&compiler, true);
            later.shine(&compiler, (true, false, layers::usual()));
            later.lit(&compiler, Kind::Threads);
            later.shift(&compiler, both);
            // For close-ups of the sheet.
            later.threads(&compiler);
            // No look is old, so this comes last.
            later.age(&compiler, false);
            later.shine(&compiler, (false, true, layers::usual()));
            later.lit(&compiler, Kind::Aged);
            later.age(&compiler, true);
            later.shine(&compiler, (true, true, layers::usual()));
            later.lit(&compiler, Kind::Faded);
            // Without the file, the next launch only has to compile them again.
            let _ = compiler.save();
        });
    }

    /// Where each pixel of a print comes from, and the version of that.
    fn shifted(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        shifts: Option<&Shifts>,
    ) -> Moved {
        let Some(shifts) = shifts else {
            return (self.still(gpu), 0);
        };
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.shifted[usize::from(small)].borrow_mut();
        let key = (shifts.clone(), extent);
        if last.find(&key).is_none() {
            let info = gpu.params(shifts.params());
            let numbers = part_numbers(gpu, shifts.numbers());
            let kernels = self.later.shift(&gpu.compiler, shifts.made());
            let [bend, shift] = kernels.get().expect("just compiled");
            let grid = shifts.nodes(extent);
            let nodes = grid.map_or_else(|| self.still(gpu), |size| gpu.linear(size));
            let plate = gpu.linear(extent);
            let entries = |plate| {
                let mut entries = vec![
                    entry(0, info.as_entire_binding()),
                    entry(1, Resource::TextureView(plate)),
                ];
                entries.extend(bound(&numbers));
                entries
            };
            if let Some(size) = grid {
                bend.run(gpu, encoder, size, &entries(&nodes));
            }
            let mut entries = entries(&plate);
            entries.push(entry(2, Resource::TextureView(&nodes)));
            shift.run(gpu, encoder, extent, &entries);
            gpu.mark(encoder, "shift");
            last.keep(key, plate);
        }
        (last.value().expect("just made").clone(), last.version())
    }

    /// The plate of a print that nothing moves.
    pub fn still(&self, gpu: &Gpu) -> Light {
        // A new texture is empty. Nobody writes to this one.
        self.still
            .get_or_init(|| gpu.empty(Default::default()))
            .clone()
    }

    /// Makes the part of a sheet under an image, or finds it. The second plate is how its threads lie.
    fn sheet(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        recipe: Recipe,
        (shifts, version): &Moved,
    ) -> [Light; 2] {
        // The texture of paper is too fine to tell whether it moved.
        let version = match recipe {
            Recipe::Paper(_) => 0,
            Recipe::Cloth(_) => *version,
        };
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.sheets[usize::from(small)].borrow_mut();
        let key = (recipe, extent, version);
        if let Some(sheet) = last.find(&key) {
            return sheet.clone();
        }
        let sheet = gpu.linear(extent);
        let lay = self.make_sheet(gpu, encoder, extent, &recipe, shifts, &sheet);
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
        shifts: &Light,
        sheet: &wgpu::TextureView,
    ) -> Light {
        let (make, info) = match recipe {
            Recipe::Paper(params) => (&self.make, gpu.params(params)),
            Recipe::Cloth(params) => (self.later.weave(&gpu.compiler), gpu.params(params)),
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
            entries.push(entry(SHIFTS, Resource::TextureView(shifts)));
        }
        make.run(gpu, encoder, extent, &entries);
        lay
    }

    /// Bends and wears a sheet. The second plate says what is left of it.
    #[allow(clippy::too_many_arguments)]
    fn wear(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        params: &mount::Params,
        recipe: Recipe,
        [sheet, lay]: &[Light; 2],
        (shifts, version): &Moved,
    ) -> [Light; 2] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.worn[usize::from(small)].borrow_mut();
        let key = (recipe, *params, extent, *version);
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
            entry(SHIFTS, Resource::TextureView(shifts)),
        ];
        wear.run(gpu, encoder, extent, &entries);
        gpu.mark(encoder, "wear");
        let plates = [worn, state];
        last.keep(key, plates.clone());
        plates
    }

    /// Lets a worn sheet get old. The plates are the sheet and its state, and what is left of its picture
    /// and of its surface; see years.wgsl.
    #[allow(clippy::too_many_arguments)]
    fn age(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        params: &mount::Params,
        recipe: Recipe,
        age: &Age,
        [made, lay]: [&Light; 2],
        [worn, state]: &[Light; 2],
        (shifts, version): &Moved,
    ) -> [Light; 4] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.aged[usize::from(small)].borrow_mut();
        let key = (recipe, *params, *age, extent, *version);
        if let Some(plates) = last.find(&key) {
            return plates.clone();
        }
        let mut history = self.history.borrow_mut();
        if history.find(&age.key).is_none() {
            history.keep(age.key, Record::new(gpu, &age.key));
        }
        let record = history.value().expect("just made");
        let [info, years] = [gpu.params(params), gpu.params(&age.params)];
        let limp = params.limp();
        // Paper does not lose any of its sheet, only of what is on it.
        let left = if limp {
            gpu.color(extent)
        } else {
            state.clone()
        };
        let [aged, picture, skin] = [gpu.linear(extent), gpu.linear(extent), gpu.color(extent)];
        let mut entries = vec![
            entry(0, info.as_entire_binding()),
            entry(1, Resource::TextureView(made)),
            entry(5, years.as_entire_binding()),
            entry(6, Resource::TextureView(worn)),
            entry(7, Resource::TextureView(state)),
            entry(8, Resource::TextureView(&record.fields)),
            entry(12, Resource::TextureView(&aged)),
            entry(13, Resource::TextureView(&picture)),
            entry(14, Resource::TextureView(&skin)),
            entry(SHIFTS, Resource::TextureView(shifts)),
        ];
        entries.extend(if limp {
            vec![
                entry(2, Resource::TextureView(lay)),
                entry(4, Resource::TextureView(&left)),
            ]
        } else {
            vec![
                entry(9, Resource::TextureView(&record.pieces)),
                entry(10, record.cracks.as_entire_binding()),
                entry(11, record.cells.as_entire_binding()),
            ]
        });
        let kernel = self.later.age(&gpu.compiler, limp);
        kernel.run(gpu, encoder, extent, &entries);
        gpu.mark(encoder, "age");
        let plates = [aged, left, picture, skin];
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
        layers: &Chosen,
        [worn, state]: [Light; 2],
        // With what is left of its surface.
        age: Option<(Age, &Light)>,
        (shifts, version): &Moved,
    ) -> [Light; 3] {
        let small = extent.width.max(extent.height) <= SMALL;
        let mut last = self.shone[usize::from(small)].borrow_mut();
        let old = age.map(|(age, _)| age);
        let key = (
            recipe,
            *params,
            old,
            *lamp,
            layers.clone(),
            extent,
            *version,
        );
        if let Some(plates) = last.find(&key) {
            return plates.clone();
        }
        let kind = (params.limp(), age.is_some(), layers.made());
        let shine = self.later.shine(&gpu.compiler, kind);
        let numbers = part_numbers(gpu, layers.numbers());
        let [info, lamp] = [gpu.params(params), gpu.params(lamp)];
        let plates = [gpu.linear(extent), gpu.linear(extent), gpu.color(extent)];
        let [scaled, added, shaded] = &plates;
        let mut entries = vec![
            entry(0, info.as_entire_binding()),
            entry(5, lamp.as_entire_binding()),
            entry(6, Resource::TextureView(&worn)),
            entry(7, Resource::TextureView(&state)),
            entry(8, Resource::TextureView(scaled)),
            entry(9, Resource::TextureView(added)),
            entry(11, Resource::TextureView(shaded)),
            entry(SHIFTS, Resource::TextureView(shifts)),
        ];
        entries.extend(age.map(|(_, skin)| entry(10, Resource::TextureView(skin))));
        entries.extend(bound(&numbers));
        shine
            .get()
            .expect("just compiled")
            .run(gpu, encoder, extent, &entries);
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
        shifts: Option<&Shifts>,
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
            .entry((paper, print.iron, print.uneven))
            .or_insert_with(|| {
                let paper = &PAPERS[paper as usize - 1];
                let table = if print.iron {
                    darkroom::iron_dyes(paper, print.uneven)
                } else {
                    darkroom::dyes(paper)
                };
                colour_table(gpu, &table, DYE_NODES)
            });
        let recipe = print.sheet.at(params.origin, params.seed);
        let shifts = self.shifted(gpu, encoder, extent, shifts);
        let [made, lay] = self.sheet(gpu, encoder, extent, recipe, &shifts);
        let mut old = None;
        let (sheet, state) = if let Some(mounting) = mounting {
            let mount = &mounting.params;
            let plates = [made.clone(), lay.clone()];
            let mut worn = self.wear(gpu, encoder, extent, mount, recipe, &plates, &shifts);
            if let Some(age) = &mounting.age {
                let [aged, left, picture, skin] = self.age(
                    gpu,
                    encoder,
                    extent,
                    mount,
                    recipe,
                    age,
                    [&made, &lay],
                    &worn,
                    &shifts,
                );
                worn = [aged, left];
                old = Some((*age, picture, skin));
            }
            let lamp = mounting.lamp.on(&params);
            let [scaled, added, shaded] = self.shine(
                gpu,
                encoder,
                extent,
                mount,
                recipe,
                &lamp,
                &mounting.layers,
                worn,
                old.as_ref().map(|(age, _, skin)| (*age, skin)),
                &shifts,
            );
            (scaled, Some([added, shaded]))
        } else {
            (made, None)
        };
        let compiler = &gpu.compiler;
        let kernels = match (mounting.is_some(), print.stained()) {
            (true, true) if old.is_some() => self.later.lit(compiler, Kind::Faded),
            (true, false) if old.is_some() => self.later.lit(compiler, Kind::Aged),
            (true, true) => self.later.lit(compiler, Kind::Threads),
            (true, false) => self.later.lit(compiler, Kind::Solid),
            (false, true) => self.later.threads(compiler),
            (false, false) => &self.current,
        };
        let spectra = self
            .spectra
            .get_or_init(|| colour_table(gpu, &enlarger::table(), enlarger::NODES));
        let spectra = entry(SPECTRA, Resource::TextureView(spectra));
        // What every step that shows the sheet reads of it.
        let mut on_sheet = vec![entry(SHEET, Resource::TextureView(&sheet))];
        if print.stained() {
            on_sheet.push(entry(LAY, Resource::TextureView(&lay)));
        }
        // How the print ends beside its sheet, for the steps that make its colours.
        let mut shade = None;
        if let Some([state, shaded]) = &state {
            on_sheet.push(entry(STATE, Resource::TextureView(state)));
            shade = Some(entry(SHADE, Resource::TextureView(shaded)));
        }
        // What every step that reads the negative needs to find its place.
        let place = state
            .is_some()
            .then(|| entry(SHIFTS, Resource::TextureView(&shifts.0)));
        if let Some((_, picture, skin)) = &old {
            on_sheet.push(entry(YEARS, Resource::TextureView(picture)));
            on_sheet.push(entry(SKIN, Resource::TextureView(skin)));
        }
        let negative = entry(0, Resource::TextureView(negative));
        let info = entry(3, info.as_entire_binding());
        let curves = entry(4, curves.as_entire_binding());
        let dyes = entry(5, Resource::TextureView(dyes));
        let between = entry(6, Resource::Sampler(&gpu.smooth));
        let rgb = entry(8, Resource::TextureView(output));
        if print.spreads == [0.0; 2] {
            let mut entries = vec![negative, info, curves, dyes, between, rgb, spectra];
            entries.extend(on_sheet);
            entries.extend(place);
            entries.extend(shade);
            kernels.direct.run(gpu, encoder, extent, &entries);
            return;
        }

        let [on_paper, in_paper] = print.spreads;
        let exposed = gpu.linear(extent);
        let target = entry(7, Resource::TextureView(&exposed));
        let mut entries = vec![
            negative.clone(),
            info.clone(),
            between.clone(),
            target,
            spectra,
        ];
        entries.extend(place.clone());
        kernels.expose.run(gpu, encoder, extent, &entries);
        let exposed = kernels.blur(gpu, encoder, extent, exposed, on_paper);
        let passed = gpu.linear(extent);
        let light = entry(1, Resource::TextureView(&exposed));
        let target = entry(7, Resource::TextureView(&passed));
        let mut entries = vec![light, info.clone(), curves, target];
        entries.extend(on_sheet.clone());
        kernels.develop.run(gpu, encoder, extent, &entries);
        let scattered = kernels.blur(gpu, encoder, extent, passed.clone(), in_paper);
        let light = entry(1, Resource::TextureView(&passed));
        let scattered = entry(2, Resource::TextureView(&scattered));
        let mut entries = vec![negative, light, scattered, info, dyes, between, rgb];
        entries.extend(on_sheet);
        entries.extend(place);
        entries.extend(shade);
        kernels.look.run(gpu, encoder, extent, &entries);
    }
}

impl Record {
    fn new(gpu: &Gpu, key: &age::Key) -> Self {
        let _span = crate::trace::span("history of a sheet");
        let history = History::new(key);
        let map = |label, [width, height]: [u32; 2], format, numbers: &[u8]| {
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let texture = gpu.texture(size, format, label, Usage::COPY_DST);
            gpu.queue.write_texture(
                texture.as_image_copy(),
                numbers,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(numbers.len() as u32 / height),
                    rows_per_image: None,
                },
                size,
            );
            texture.create_view(&Default::default())
        };
        let list = |label, numbers: &[u8]| gpu.buffer(label, wgpu::BufferUsages::STORAGE, numbers);
        use wgpu::TextureFormat::{R32Float, Rg32Float};
        Self {
            fields: map(
                "history",
                history.size,
                Rg32Float,
                bytemuck::cast_slice(&history.fields),
            ),
            pieces: map(
                "pieces of a sheet",
                history.pieces_size,
                R32Float,
                bytemuck::cast_slice(&history.pieces),
            ),
            cracks: list("cracks", bytemuck::cast_slice(&history.cracks)),
            cells: list("cells of cracks", bytemuck::cast_slice(&history.cells)),
        }
    }
}

/// Buffers with the numbers of parts, and their bindings.
fn part_numbers<'a>(
    gpu: &Gpu,
    numbers: impl Iterator<Item = (u32, &'a [u8])>,
) -> Vec<(u32, wgpu::Buffer)> {
    numbers
        .map(|(binding, bytes)| {
            let usage = wgpu::BufferUsages::UNIFORM;
            (binding, gpu.buffer("part", usage, bytes))
        })
        .collect()
}

fn bound(numbers: &[(u32, wgpu::Buffer)]) -> impl Iterator<Item = wgpu::BindGroupEntry<'_>> {
    let numbers = numbers.iter();
    numbers.map(|(binding, own)| entry(*binding, own.as_entire_binding()))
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
