//! ONNX Runtime through its C interface, with only what the erase models need.
//!
//! The library loads at first use, so the app also starts without it. Its interface is a table of
//! functions that only ever grows at the end; the places below are from version 1.29.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

const VERSION: u32 = 29;

type Result<T> = std::result::Result<T, String>;
type Raw = *mut c_void;
type Status = *mut c_void;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> Raw;
    fn dlsym(library: Raw, name: *const c_char) -> Raw;
}

/// OrtApiBase of <onnxruntime_c_api.h>.
#[repr(C)]
struct Base {
    api: extern "C" fn(u32) -> *const Raw,
    version: extern "C" fn() -> *const c_char,
}

struct Runtime {
    table: *const Raw,
    env: Raw,
    /// Where tensors in ordinary memory are.
    memory: Raw,
    allocator: Raw,
    /// The NPU, or why there is none.
    npu: OnceLock<Result<usize>>,
}

// The library may be used from any thread.
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

/// Calls the function at a place in the table, and returns what it returns.
macro_rules! raw {
    ($runtime:expr, $place:literal, ($($kind:ty),*) -> $result:ty, $($argument:expr),*) => {{
        let function: unsafe extern "C" fn($($kind),*) -> $result =
            unsafe { std::mem::transmute(*$runtime.table.add($place)) };
        unsafe { function($($argument),*) }
    }};
}

/// The same for functions that return a status.
macro_rules! call {
    ($runtime:expr, $place:literal, ($($kind:ty),*), $($argument:expr),*) => {
        $runtime.check(raw!($runtime, $place, ($($kind),*) -> Status, $($argument),*))
    };
}

impl Runtime {
    fn new() -> Result<Self> {
        const LOCAL_NOW: c_int = 2;
        const WARNING: c_int = 2;
        const ARENA: c_int = 1;
        const DEFAULT: c_int = 0;
        let table = unsafe {
            let library = dlopen(c"libonnxruntime.so".as_ptr(), LOCAL_NOW);
            let base = if library.is_null() {
                null_mut()
            } else {
                dlsym(library, c"OrtGetApiBase".as_ptr())
            };
            if base.is_null() {
                return Err("The app came without ONNX Runtime".into());
            }
            let base: extern "C" fn() -> *const Base = std::mem::transmute(base);
            ((*base()).api)(VERSION)
        };
        if table.is_null() {
            return Err("ONNX Runtime is too old".into());
        }
        let mut runtime = Self {
            table,
            env: null_mut(),
            memory: null_mut(),
            allocator: null_mut(),
            npu: OnceLock::new(),
        };
        let mut env = null_mut();
        let name = c"grainlegit".as_ptr();
        call!(
            runtime,
            3,
            (c_int, *const c_char, *mut Raw),
            WARNING,
            name,
            &mut env
        )?;
        runtime.env = env;
        let mut memory = null_mut();
        call!(
            runtime,
            69,
            (c_int, c_int, *mut Raw),
            ARENA,
            DEFAULT,
            &mut memory
        )?;
        runtime.memory = memory;
        let mut allocator = null_mut();
        call!(runtime, 78, (*mut Raw), &mut allocator)?;
        runtime.allocator = allocator;
        Ok(runtime)
    }

    fn get() -> Result<&'static Self> {
        static RUNTIME: OnceLock<Result<Runtime>> = OnceLock::new();
        RUNTIME
            .get_or_init(Self::new)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn check(&self, status: Status) -> Result<()> {
        if status.is_null() {
            return Ok(());
        }
        let text = raw!(self, 2, (Status) -> *const c_char, status);
        let text = unsafe { CStr::from_ptr(text) };
        let text = text.to_string_lossy().into_owned();
        raw!(self, 93, (Status) -> (), status);
        Err(text)
    }

    /// The Hexagon NPU, through Qualcomm's provider in the app's folder of libraries.
    fn npu(&self, libraries: &Path) -> Result<Raw> {
        const PROVIDER: &CStr = c"QNNExecutionProvider";
        const NPU: c_int = 2;
        let find = || {
            let path = libraries.join("libonnxruntime_providers_qnn.so");
            let path =
                CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let name = PROVIDER.as_ptr();
            let (env, path) = (self.env, path.as_ptr());
            call!(
                self,
                301,
                (Raw, *const c_char, *const c_char),
                env,
                name,
                path
            )?;
            let (mut devices, mut count): (*const Raw, usize) = (null(), 0);
            call!(
                self,
                303,
                (Raw, *mut *const Raw, *mut usize),
                env,
                &mut devices,
                &mut count
            )?;
            for index in 0..count {
                let device = unsafe { *devices.add(index) };
                let name = raw!(self, 312, (Raw) -> *const c_char, device);
                let hardware = raw!(self, 316, (Raw) -> Raw, device);
                let kind = raw!(self, 307, (Raw) -> c_int, hardware);
                if kind == NPU && unsafe { CStr::from_ptr(name) } == PROVIDER {
                    return Ok(device as usize);
                }
            }
            Err("QNN did not expose the Hexagon NPU".into())
        };
        let device = self.npu.get_or_init(find).clone()?;
        Ok(device as Raw)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Float,
    Byte,
    /// Half of a float.
    Half,
}

impl Kind {
    fn new(number: c_int) -> Result<Self> {
        match number {
            1 => Ok(Self::Float),
            2 => Ok(Self::Byte),
            10 => Ok(Self::Half),
            other => Err(format!("Unsupported tensor type {other}")),
        }
    }

    fn number(self) -> c_int {
        match self {
            Self::Float => 1,
            Self::Byte => 2,
            Self::Half => 10,
        }
    }
}

/// Numbers in a shape.
pub struct Tensor {
    value: Raw,
    /// What the value points to, unless the library owns it.
    _data: Vec<u32>,
}

unsafe impl Send for Tensor {}

impl Drop for Tensor {
    fn drop(&mut self) {
        if let Ok(runtime) = Runtime::get() {
            raw!(runtime, 96, (Raw) -> (), self.value);
        }
    }
}

impl Tensor {
    fn new(shape: &[i64], kind: Kind, bytes: &[u8]) -> Result<Self> {
        let runtime = Runtime::get()?;
        // Whole words, so that floats are aligned.
        let mut data = vec![0_u32; bytes.len().div_ceil(4)];
        bytemuck::cast_slice_mut(&mut data)[..bytes.len()].copy_from_slice(bytes);
        let mut value = null_mut();
        call!(
            runtime,
            49,
            (Raw, Raw, usize, *const i64, usize, c_int, *mut Raw),
            runtime.memory,
            data.as_mut_ptr().cast(),
            bytes.len(),
            shape.as_ptr(),
            shape.len(),
            kind.number(),
            &mut value
        )?;
        Ok(Self { value, _data: data })
    }

    pub fn floats(shape: &[i64], values: &[f32]) -> Result<Self> {
        Self::new(shape, Kind::Float, bytemuck::cast_slice(values))
    }

    pub fn bytes(shape: &[i64], values: &[u8]) -> Result<Self> {
        Self::new(shape, Kind::Byte, values)
    }

    /// Copies the numbers out, as floats.
    pub fn read(&self) -> Result<Vec<f32>> {
        let runtime = Runtime::get()?;
        let mut info = null_mut();
        call!(runtime, 65, (Raw, *mut Raw), self.value, &mut info)?;
        let (mut kind, mut count) = (0, 0_usize);
        let known = call!(runtime, 60, (Raw, *mut c_int), info, &mut kind)
            .and_then(|()| call!(runtime, 64, (Raw, *mut usize), info, &mut count));
        raw!(runtime, 99, (Raw) -> (), info);
        known?;
        let mut data = null_mut();
        call!(runtime, 51, (Raw, *mut Raw), self.value, &mut data)?;
        // The tensor has `count` numbers of this kind.
        Ok(unsafe {
            match Kind::new(kind)? {
                Kind::Float => std::slice::from_raw_parts(data.cast::<f32>(), count).to_vec(),
                Kind::Byte => std::slice::from_raw_parts(data.cast::<u8>(), count)
                    .iter()
                    .map(|&v| v.into())
                    .collect(),
                Kind::Half => std::slice::from_raw_parts(data.cast::<u16>(), count)
                    .iter()
                    .map(|&v| from_half(v))
                    .collect(),
            }
        })
    }
}

fn from_half(half: u16) -> f32 {
    let sign = if half >> 15 == 0 { 1.0 } else { -1.0 };
    let (exponent, fraction) = (i32::from(half >> 10 & 31), f32::from(half & 1023));
    sign * match exponent {
        0 => fraction * 2.0_f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1024.0 + fraction) * 2.0_f32.powi(exponent - 25),
    }
}

/// Rounds to the nearest half, and to the even one of two.
fn to_half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    let size = f32::from_bits(bits & 0x7fff_ffff);
    if size.is_nan() {
        return sign | 0x7e00;
    }
    if size >= 65520.0 {
        return sign | 0x7c00;
    }
    if size < 2.0_f32.powi(-14) {
        // A multiple of the smallest half. The largest one is the first normal half.
        return sign | (size * 2.0_f32.powi(24)).round_ties_even() as u16;
    }
    let exponent = (size.to_bits() >> 23) as i32 - 127;
    let fraction = (size * 2.0_f32.powi(10 - exponent)).round_ties_even() as i32;
    // A fraction that rounds up to 2048 moves on to the next exponent by itself.
    sign | (((exponent + 14) << 10) + fraction) as u16
}

struct Input {
    name: CString,
    kind: Kind,
    shape: Vec<i64>,
}

/// A loaded model.
pub struct Session {
    session: Raw,
    inputs: Vec<Input>,
    outputs: Vec<CString>,
}

unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(runtime) = Runtime::get() {
            raw!(runtime, 95, (Raw) -> (), self.session);
        }
    }
}

pub enum Model<'a> {
    /// The whole file. It runs on the CPU.
    Bytes(&'a [u8]),
    /// A file that runs on the CPU.
    Cpu(&'a Path),
    /// A file compiled for the NPU, and the app's folder of libraries.
    Npu(&'a Path, &'a Path),
}

impl Session {
    pub fn open(model: Model) -> Result<Self> {
        let runtime = Runtime::get()?;
        let mut options = null_mut();
        call!(runtime, 10, (*mut Raw), &mut options)?;
        let session = Self::create(runtime, options, model);
        raw!(runtime, 100, (Raw) -> (), options);
        let mut session = Self {
            session: session?,
            inputs: Vec::new(),
            outputs: Vec::new(),
        };
        session.describe(runtime)?;
        Ok(session)
    }

    fn create(runtime: &Runtime, options: Raw, model: Model) -> Result<Raw> {
        call!(runtime, 24, (Raw, c_int), options, 4)?;
        let mut session = null_mut();
        let path = match model {
            Model::Bytes(bytes) => {
                call!(
                    runtime,
                    8,
                    (Raw, *const u8, usize, Raw, *mut Raw),
                    runtime.env,
                    bytes.as_ptr(),
                    bytes.len(),
                    options,
                    &mut session
                )?;
                return Ok(session);
            }
            Model::Cpu(path) => path,
            Model::Npu(path, libraries) => {
                let npu = [runtime.npu(libraries)?];
                let keys = [c"backend_type".as_ptr(), c"htp_performance_mode".as_ptr()];
                let values = [c"htp".as_ptr(), c"burst".as_ptr()];
                type Texts = *const *const c_char;
                call!(
                    runtime,
                    304,
                    (Raw, Raw, *const Raw, usize, Texts, Texts, usize),
                    options,
                    runtime.env,
                    npu.as_ptr(),
                    npu.len(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    keys.len()
                )?;
                // Otherwise a model that does not fit the NPU would crawl on the CPU.
                let key = c"session.disable_cpu_ep_fallback".as_ptr();
                let texts = (key, c"1".as_ptr());
                call!(
                    runtime,
                    130,
                    (Raw, *const c_char, *const c_char),
                    options,
                    texts.0,
                    texts.1
                )?;
                path
            }
        };
        let path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        call!(
            runtime,
            7,
            (Raw, *const c_char, Raw, *mut Raw),
            runtime.env,
            path.as_ptr(),
            options,
            &mut session
        )?;
        Ok(session)
    }

    fn describe(&mut self, runtime: &Runtime) -> Result<()> {
        let session = self.session;
        let own = |name: *mut c_char| {
            let text = unsafe { CStr::from_ptr(name) }.to_owned();
            call!(runtime, 76, (Raw, Raw), runtime.allocator, name.cast())?;
            Ok::<_, String>(text)
        };
        let mut count = 0_usize;
        call!(runtime, 30, (Raw, *mut usize), session, &mut count)?;
        type Name = *mut *mut c_char;
        for index in 0..count {
            let mut name = null_mut();
            let allocator = runtime.allocator;
            call!(
                runtime,
                36,
                (Raw, usize, Raw, Name),
                session,
                index,
                allocator,
                &mut name
            )?;
            let name = own(name)?;
            let mut info = null_mut();
            call!(
                runtime,
                33,
                (Raw, usize, *mut Raw),
                session,
                index,
                &mut info
            )?;
            let input = Self::describe_input(runtime, info, name);
            raw!(runtime, 98, (Raw) -> (), info);
            self.inputs.push(input?);
        }
        call!(runtime, 31, (Raw, *mut usize), session, &mut count)?;
        for index in 0..count {
            let mut name = null_mut();
            let allocator = runtime.allocator;
            call!(
                runtime,
                37,
                (Raw, usize, Raw, Name),
                session,
                index,
                allocator,
                &mut name
            )?;
            self.outputs.push(own(name)?);
        }
        Ok(())
    }

    fn describe_input(runtime: &Runtime, info: Raw, name: CString) -> Result<Input> {
        // This belongs to `info`.
        let mut tensor = null_mut();
        call!(runtime, 55, (Raw, *mut Raw), info, &mut tensor)?;
        if tensor.is_null() {
            return Err(format!("{name:?} is not a tensor"));
        }
        let (mut kind, mut rank) = (0, 0_usize);
        call!(runtime, 60, (Raw, *mut c_int), tensor, &mut kind)?;
        call!(runtime, 61, (Raw, *mut usize), tensor, &mut rank)?;
        let mut shape = vec![0_i64; rank];
        call!(
            runtime,
            62,
            (Raw, *mut i64, usize),
            tensor,
            shape.as_mut_ptr(),
            rank
        )?;
        Ok(Input {
            name,
            kind: Kind::new(kind)?,
            shape,
        })
    }

    /// Names of the inputs.
    pub fn inputs(&self) -> impl Iterator<Item = &str> {
        self.inputs
            .iter()
            .filter_map(|input| input.name.to_str().ok())
    }

    /// Makes a tensor of the type and shape that an input wants.
    pub fn tensor(&self, name: &str, values: &[f32]) -> Result<Tensor> {
        let mut inputs = self.inputs.iter();
        let input = inputs
            .find(|input| input.name.to_bytes() == name.as_bytes())
            .ok_or_else(|| format!("The model has no input {name}"))?;
        match input.kind {
            Kind::Float => Tensor::floats(&input.shape, values),
            Kind::Half => {
                let halves: Vec<u16> = values.iter().map(|&v| to_half(v)).collect();
                Tensor::new(&input.shape, Kind::Half, bytemuck::cast_slice(&halves))
            }
            Kind::Byte => Err(format!("{name} does not take floats")),
        }
    }

    /// Returns the outputs with their names.
    pub fn run(&self, inputs: &[(&str, &Tensor)]) -> Result<Vec<(String, Tensor)>> {
        let runtime = Runtime::get()?;
        let names: Vec<CString> = inputs
            .iter()
            .map(|(name, _)| CString::new(*name).map_err(|e| e.to_string()))
            .collect::<Result<_>>()?;
        let names: Vec<_> = names.iter().map(|name| name.as_ptr()).collect();
        let values: Vec<Raw> = inputs.iter().map(|(_, tensor)| tensor.value).collect();
        let wanted: Vec<_> = self.outputs.iter().map(|name| name.as_ptr()).collect();
        let mut results: Vec<Raw> = vec![null_mut(); wanted.len()];
        type Names = *const *const c_char;
        let done = call!(
            runtime,
            9,
            (Raw, Raw, Names, *const Raw, usize, Names, usize, *mut Raw),
            self.session,
            null_mut(),
            names.as_ptr(),
            values.as_ptr(),
            values.len(),
            wanted.as_ptr(),
            wanted.len(),
            results.as_mut_ptr()
        );
        let results: Vec<_> = self
            .outputs
            .iter()
            .zip(results)
            .filter(|(_, value)| !value.is_null())
            .map(|(name, value)| {
                let tensor = Tensor {
                    value,
                    _data: Vec::new(),
                };
                (name.to_string_lossy().into_owned(), tensor)
            })
            .collect();
        done?;
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_survive_the_way_there_and_back() {
        for bits in 0..=u16::MAX {
            let value = from_half(bits);
            if !value.is_nan() {
                assert_eq!(to_half(value), bits, "{value}");
            }
        }
        assert_eq!(to_half(1.0 + 1.0 / 2048.0), 0x3c00);
        assert_eq!(to_half(1.0 + 3.0 / 2048.0), 0x3c02);
        assert_eq!(to_half(1e6), 0x7c00);
    }
}
