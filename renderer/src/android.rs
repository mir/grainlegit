use crate::detail;
use crate::edit::{AndroidEdit, Edit};
use crate::gain::GainMap;
use crate::gpu::{Gpu, Image, INTERRUPT, INTERRUPTED};
use crate::preview::{Frame, Photo, Presenter};
use crate::source::{self, Patch, PatchGrain};
use jni::objects::{
    JBooleanArray, JByteBuffer, JClass, JFloatArray, JIntArray, JObject, JObjectArray, JString,
};
use jni::sys::{jboolean, jfloat, jint, jlong, jobject, jstring};
use jni::JNIEnv;
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::NonNull;

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jobject) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}

#[link(name = "jnigraphics")]
extern "C" {
    fn AndroidBitmap_getInfo(
        env: *mut jni::sys::JNIEnv,
        bitmap: jobject,
        info: *mut BitmapInfo,
    ) -> i32;
    fn AndroidBitmap_lockPixels(
        env: *mut jni::sys::JNIEnv,
        bitmap: jobject,
        pixels: *mut *mut c_void,
    ) -> i32;
    fn AndroidBitmap_unlockPixels(env: *mut jni::sys::JNIEnv, bitmap: jobject) -> i32;
}

#[link(name = "log")]
extern "C" {
    fn __android_log_write(
        priority: i32,
        tag: *const std::ffi::c_char,
        text: *const std::ffi::c_char,
    ) -> i32;
}

fn log(message: &str) {
    if let Ok(text) = std::ffi::CString::new(message) {
        unsafe { __android_log_write(4, c"Grainlegit".as_ptr(), text.as_ptr()) };
    }
}

struct Window(NonNull<c_void>);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}

struct Surface {
    surface: wgpu::Surface<'static>,
    _window: Window, // The surface is dropped before its retained native window.
    config: wgpu::SurfaceConfiguration,
    presenter: Presenter,
}

impl Surface {
    fn open(
        instance: &wgpu::Instance,
        env: &JNIEnv,
        surface: &JObject,
    ) -> Result<(wgpu::Surface<'static>, Window), String> {
        let pointer = unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) };
        let window = Window(NonNull::new(pointer).ok_or("Android surface is unavailable")?);
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(AndroidDisplayHandle::new().into()),
            raw_window_handle: AndroidNdkWindowHandle::new(window.0).into(),
        };
        // Window owns the ANativeWindow reference for the entire surface lifetime.
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.map_err(|error| error.to_string())?;
        Ok((surface, window))
    }

    fn new(
        surface: wgpu::Surface<'static>,
        window: Window,
        adapter: &wgpu::Adapter,
        gpu: &Gpu,
    ) -> Result<Self, String> {
        let mut config = surface
            .get_default_config(adapter, 1, 1)
            .ok_or("GPU cannot present to this Android surface")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        let caps = surface.get_capabilities(adapter);
        if let Some(format) = caps
            .formats
            .iter()
            .copied()
            .find(|format| !format.has_srgb_suffix())
        {
            config.format = format;
        }
        log(&format!(
            "Surface format {:?}; modes {:?}",
            config.format, caps.present_modes
        ));
        let errors = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let presenter = Presenter::new(gpu, config.format);
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(error.to_string());
        }
        config.width = 0;
        config.height = 0;
        Ok(Self {
            surface,
            _window: window,
            config,
            presenter,
        })
    }

    fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if (self.config.width, self.config.height) != (width, height) {
            self.config.width = width;
            self.config.height = height;
            if width > 0 && height > 0 {
                self.surface.configure(device, &self.config);
            }
        }
    }
}

struct Engine {
    surface: Option<Surface>,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    gpu: Gpu,
    photo: Option<Photo>,
    export_lens: Option<crate::lens::LensLight>,
    stock_source: Option<(jlong, (wgpu::Texture, Option<GainMap>))>,
}

impl Engine {
    fn new(env: &JNIEnv, surface: &JObject) -> Result<Self, String> {
        let start = std::time::Instant::now();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            flags: wgpu::InstanceFlags::empty(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let (surface, window) = Surface::open(&instance, env, surface)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
            compatible_surface: Some(&surface),
        }))
        .map_err(|error| error.to_string())?;
        let version = {
            let vk = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }
                .ok_or("Android requires a Vulkan adapter")?;
            // Both handles are borrowed from the live wgpu Vulkan adapter.
            let properties = unsafe {
                vk.shared_instance()
                    .raw_instance()
                    .get_physical_device_properties(vk.raw_physical_device())
            };
            properties.api_version
        };
        let major = (version >> 22) & 0x7f;
        let minor = (version >> 12) & 0x3ff;
        if (major, minor) < (1, 3) {
            return Err(format!(
                "Grainlegit requires Vulkan 1.3 (found {major}.{minor})"
            ));
        }
        let limits = adapter.limits();
        log(&format!(
            "Vulkan {major}.{minor}.{} {:?}; max texture {}; workgroup storage {}; storage binding {}",
            version & 0xfff, adapter.get_info(), limits.max_texture_dimension_2d,
            limits.max_compute_workgroup_storage_size, limits.max_storage_buffer_binding_size,
        ));
        for format in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba32Float,
        ] {
            let features = adapter.get_texture_format_features(format);
            log(&format!(
                "{format:?} supports {:?}",
                features.allowed_usages
            ));
        }
        let gpu = pollster::block_on(Gpu::new(&adapter))?;
        log(&format!("GPU clock control: {}", gpu.has_clock()));
        let surface = Surface::new(surface, window, &adapter, &gpu)?;
        log(&format!(
            "Vulkan setup {:.1} ms",
            start.elapsed().as_secs_f64() * 1000.0
        ));
        Ok(Self {
            surface: Some(surface),
            instance,
            adapter,
            gpu,
            photo: None,
            export_lens: None,
            stock_source: None,
        })
    }

    /// Draws a frame and returns whether its grain is approximate; see [Frame::live].
    fn draw(&mut self, frame: Frame) -> Result<bool, String> {
        let Some(surface) = self.surface.as_ref() else {
            return Ok(false);
        };
        let size = [surface.config.width, surface.config.height];
        if size.contains(&0) {
            return Ok(false);
        }
        // Finish the film processing before taking a buffer from the surface. The UI composites the
        // preview, so a buffer queued while the GPU is still busy would stall the UI until it finishes.
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor film"),
            });
        let prepared = surface.presenter.prepare(
            &self.gpu,
            &mut encoder,
            size,
            self.photo.as_mut(),
            &frame,
        )?;
        let processed = self
            .gpu
            .queue
            .submit([encoder.finish()])
            .ok_or(crate::gpu::SUBMIT_FAILED)?;
        self.gpu
            .device
            .poll(crate::gpu::wait_for(processed))
            .map_err(|error| format!("GPU completion failed {error:?}"))?;
        use wgpu::CurrentSurfaceTexture::{Lost, Outdated, Suboptimal, Success};
        let current = match surface.surface.get_current_texture() {
            Outdated | Lost => {
                surface.surface.configure(&self.gpu.device, &surface.config);
                surface.surface.get_current_texture()
            }
            current => current,
        };
        let texture = match current {
            Success(texture) | Suboptimal(texture) => texture,
            status => return Err(format!("No surface texture: {status:?}")),
        };
        let view = texture.texture.create_view(&Default::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor preview"),
            });
        surface
            .presenter
            .draw(&mut encoder, &view, prepared.bindings.as_ref());
        // Do not wait for this small pass: it queues behind the UI's own GPU work, and the next
        // frame can start meanwhile.
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.queue.present(texture);
        Ok(prepared.live)
    }
}

struct LockedBitmap<'bitmap, 'local> {
    env: *mut jni::sys::JNIEnv,
    bitmap: &'bitmap JObject<'local>,
    pixels: NonNull<c_void>,
    info: BitmapInfo,
}

impl<'bitmap, 'local> LockedBitmap<'bitmap, 'local> {
    fn new(env: &JNIEnv, bitmap: &'bitmap JObject<'local>) -> Result<Self, String> {
        let env = env.get_raw();
        let mut info = BitmapInfo::default();
        if unsafe { AndroidBitmap_getInfo(env, bitmap.as_raw(), &mut info) } != 0
            || info.format != 1
        {
            return Err("Expected a software RGBA_8888 bitmap".into());
        }
        let mut pointer = std::ptr::null_mut();
        let status = unsafe { AndroidBitmap_lockPixels(env, bitmap.as_raw(), &mut pointer) };
        if status != 0 {
            return Err(format!(
                "Android could not lock the bitmap pixels ({status})"
            ));
        }
        let Some(pixels) = NonNull::new(pointer) else {
            unsafe { AndroidBitmap_unlockPixels(env, bitmap.as_raw()) };
            return Err("Android returned empty bitmap pixels".into());
        };
        Ok(Self {
            env,
            bitmap,
            pixels,
            info,
        })
    }

    fn upload(&self, gpu: &Gpu) -> Result<wgpu::Texture, String> {
        let BitmapInfo {
            width,
            height,
            stride,
            ..
        } = self.info;
        let size = usize::try_from(u64::from(stride) * u64::from(height))
            .map_err(|_| "Bitmap is too large")?;
        // Pixel memory is valid until this guard unlocks the JNI bitmap.
        let rgba = unsafe { std::slice::from_raw_parts(self.pixels.as_ptr().cast::<u8>(), size) };
        gpu.upload_texture([width, height], stride, rgba)
    }
}

impl Drop for LockedBitmap<'_, '_> {
    fn drop(&mut self) {
        unsafe { AndroidBitmap_unlockPixels(self.env, self.bitmap.as_raw()) };
    }
}

fn prepare_source(env: &JNIEnv, gpu: &Gpu, tile: &JObject) -> Result<wgpu::Texture, String> {
    // Local references are confined to this JNI call. Release each layer as soon as its upload
    // has copied the bitmap, so a photo with many edits cannot fill the local reference table.
    let mut env = unsafe { env.unsafe_clone() };
    let spec = JFloatArray::from(object_field(&mut env, tile, "spec", "[F")?);
    let [width, height, ox, oy, dx, dy, clamp_edges, a, b, c, d, e, f, g, h, i] =
        float_array(&env, &spec)?;
    let size = [width as u32, height as u32];
    gpu.image_extent(size)?;
    let grid = [ox, oy, dx, dy];
    if dx <= 0.0 || dy <= 0.0 {
        return Err("Invalid source sampling scale".into());
    }
    let transform = [a, b, c, d, e, f, g, h, i];
    let bitmap = object_field(&mut env, tile, "bitmap", "Landroid/graphics/Bitmap;")?;
    let input = if bitmap.is_null() {
        None
    } else {
        Some(LockedBitmap::new(&env, &bitmap)?.upload(gpu)?)
    };
    let layers = JObjectArray::from(object_field(
        &mut env,
        tile,
        "layers",
        "[Landroid/graphics/Bitmap;",
    )?);
    let keys = JObjectArray::from(object_field(
        &mut env,
        tile,
        "layerKeys",
        "[Ljava/lang/String;",
    )?);
    let settings = JFloatArray::from(object_field(&mut env, tile, "patchSettings", "[F")?);
    let count = env
        .get_array_length(&layers)
        .map_err(|error| error.to_string())?;
    const PATCH_FLOATS: usize = 31;
    if count % 2 != 0
        || env.get_array_length(&keys).map_err(|e| e.to_string())? != count
        || env
            .get_array_length(&settings)
            .map_err(|error| error.to_string())?
            != count / 2 * PATCH_FLOATS as i32
    {
        return Err("Invalid retouch layers".into());
    }

    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if let Some(base) = &input {
        for index in (0..count).step_by(2) {
            let fill = patch_layer(&mut env, gpu, &layers, &keys, index)?
                .ok_or("Missing retouch layer")?;
            let detail = patch_layer(&mut env, gpu, &layers, &keys, index + 1)?;
            let mut words = [0.0; PATCH_FLOATS];
            env.get_float_array_region(&settings, index / 2 * PATCH_FLOATS as i32, &mut words)
                .map_err(|error| error.to_string())?;
            if !words.iter().all(|v| v.is_finite()) {
                return Err("Invalid retouch settings".into());
            }
            let [left, top, right, bottom, seed_low, seed_high, shadows, midtones, highlights, chroma, unit, tone_mean, tone_slope, a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, r, gr, gg, br, bg, bb] =
                words;
            gpu.source.composite(
                gpu,
                &mut encoder,
                base,
                grid,
                Patch {
                    fill: &fill,
                    detail: detail.as_ref(),
                    destination: [left, top, right, bottom],
                    seed: seed_low as u32 | ((seed_high as u32) << 16),
                    noise: [shadows, midtones, highlights, chroma],
                    grain: PatchGrain {
                        unit,
                        tone_mean,
                        tone_slope,
                        amplitudes: [
                            [a0, a1, a2, 0.0],
                            [a3, a4, a5, 0.0],
                            [a6, a7, a8, 0.0],
                            [a9, a10, a11, 0.0],
                        ],
                        mix: [[r, 0.0, 0.0, 0.0], [gr, gg, 0.0, 0.0], [br, bg, bb, 0.0]],
                        normalization: if unit > 0.0 {
                            detail::normalization()
                        } else {
                            [1.0; 4]
                        },
                    },
                },
            )?;
        }
    }
    let texture = gpu.source.warp(
        gpu,
        &mut encoder,
        input,
        size,
        Some(transform),
        clamp_edges != 0.0,
    )?;
    gpu.queue.submit([encoder.finish()]);
    Ok(texture)
}

/// The photo's HDR gain map, placed over the tile's output.
fn prepare_gain(env: &JNIEnv, gpu: &Gpu, tile: &JObject) -> Result<Option<GainMap>, String> {
    let mut env = unsafe { env.unsafe_clone() };
    let bitmap = object_field(&mut env, tile, "gain", "Landroid/graphics/Bitmap;")?;
    if bitmap.is_null() {
        return Ok(None);
    }
    let settings = JFloatArray::from(object_field(&mut env, tile, "gainSettings", "[F")?);
    let settings: [f32; 18] = float_array(&env, &settings)?;
    let map = LockedBitmap::new(&env, &bitmap)?.upload(gpu)?;
    let half = |start: usize| std::array::from_fn(|index| settings[start + index]);
    GainMap::new(&map, half(0), half(9)).map(Some)
}

fn prepare_image(
    env: &JNIEnv,
    gpu: &Gpu,
    tile: &JObject,
    origin: [u32; 2],
) -> Result<Image, String> {
    let mut image = gpu.image(prepare_source(env, gpu, tile)?, origin);
    image.gain = prepare_gain(env, gpu, tile)?;
    Ok(image)
}

fn patch_layer(
    env: &mut JNIEnv,
    gpu: &Gpu,
    layers: &JObjectArray,
    keys: &JObjectArray,
    index: jint,
) -> Result<Option<wgpu::Texture>, String> {
    let key = env
        .get_object_array_element(keys, index)
        .map_err(|e| e.to_string())?;
    if key.is_null() {
        return Ok(None);
    }
    let key = env.auto_local(JString::from(key));
    let name = env.get_string(&key).map_err(|e| e.to_string())?.into();
    gpu.retouch_layer(name, || {
        let bitmap = env
            .get_object_array_element(layers, index)
            .map_err(|e| e.to_string())?;
        let bitmap = env.auto_local(bitmap);
        let pixels = LockedBitmap::new(env, &bitmap)?;
        pixels.upload(gpu)
    })
    .map(Some)
}

fn object_field<'local>(
    env: &mut JNIEnv<'local>,
    object: &JObject,
    name: &str,
    signature: &str,
) -> Result<JObject<'local>, String> {
    env.get_field(object, name, signature)
        .and_then(|field| field.l())
        .map_err(|error| error.to_string())
}

fn float_array<const N: usize>(env: &JNIEnv, array: &JFloatArray) -> Result<[f32; N], String> {
    let length = env
        .get_array_length(array)
        .map_err(|error| error.to_string())?;
    if length as usize != N {
        return Err("Unexpected renderer settings size".into());
    }
    let mut values = [0.0; N];
    env.get_float_array_region(array, 0, &mut values)
        .map_err(|error| error.to_string())?;
    if !values.iter().all(|value| value.is_finite()) {
        return Err("Non-finite renderer settings".into());
    }
    Ok(values)
}

fn read_source(gpu: &Gpu, env: &JNIEnv, tile: &JObject) -> Result<Vec<u8>, String> {
    let source = prepare_source(env, gpu, tile)?;
    let encoder = gpu.device.create_command_encoder(&Default::default());
    gpu.read_rgb_texture(encoder, &source, [0, 0, source.width(), source.height()])
}

fn call<T: Default>(mut env: JNIEnv, body: impl FnOnce(&JNIEnv) -> Result<T, String>) -> T {
    let result = catch_unwind(AssertUnwindSafe(|| body(&env)));
    let error = match result {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error,
        Err(panic) => panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("Native renderer failed")
            .to_owned(),
    };
    let _ = env.throw_new("java/lang/IllegalStateException", error);
    T::default()
}

fn with_engine<T>(
    handle: jlong,
    use_engine: impl FnOnce(&mut Engine) -> Result<T, String>,
) -> Result<T, String> {
    if handle == 0 {
        return Err("The renderer is not initialized".into());
    }
    // Renderer.kt confines all calls and ownership of this handle to one thread.
    use_engine(unsafe { &mut *(handle as *mut Engine) })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_mount(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    surface: JObject,
) -> jlong {
    call(env, |env| {
        if surface.is_null() {
            return with_engine(handle, |engine| {
                engine.surface = None;
                engine.gpu.raise_clock(false);
                engine.gpu.trim(0);
                Ok(handle)
            });
        }
        if handle == 0 {
            return Ok(Box::into_raw(Box::new(Engine::new(env, &surface)?)) as jlong);
        }
        with_engine(handle, |engine| {
            let (surface, window) = Surface::open(&engine.instance, env, &surface)?;
            engine.surface = Some(Surface::new(surface, window, &engine.adapter, &engine.gpu)?);
            Ok(handle)
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_resize(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    width: jint,
    height: jint,
) {
    call(env, |_| {
        with_engine(handle, |engine| {
            if let Some(surface) = engine.surface.as_mut() {
                surface.resize(
                    &engine.gpu.device,
                    width.max(0) as u32,
                    height.max(0) as u32,
                );
            }
            Ok(())
        })
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_setSource(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    width: jint,
    height: jint,
    seed: jlong,
) {
    call(env, |env| {
        with_engine(handle, |engine| {
            if tile.is_null() {
                engine.photo = None;
                engine.stock_source = None;
                return Ok(());
            }
            if width <= 0 || height <= 0 {
                return Err("Invalid source dimensions".into());
            }
            let mut fit = prepare_image(env, &engine.gpu, &tile, [0, 0])?;
            fit.interactive = true;
            engine.photo = Some(Photo {
                size: [width as u32, height as u32],
                seed: seed as u64,
                fit,
                detail: None,
                lens_light: None,
            });
            Ok(())
        })
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_setDetail(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    x: jint,
    y: jint,
) {
    call(env, |env| {
        with_engine(handle, |engine| {
            if let Some(photo) = engine.photo.as_mut() {
                let source = prepare_source(env, &engine.gpu, &tile)?;
                if x < 0
                    || y < 0
                    || x as u32 + source.width() > photo.size[0]
                    || y as u32 + source.height() > photo.size[1]
                {
                    return Err("Preview crop is outside the photo".into());
                }
                let mut detail = engine.gpu.image(source, [x as u32, y as u32]);
                detail.gain = prepare_gain(env, &engine.gpu, &tile)?;
                detail.interactive = true;
                photo.detail = Some(detail);
            }
            Ok(())
        })
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_draw(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    edit: JFloatArray,
    compare: jboolean,
    x: jfloat,
    y: jfloat,
    scale: jfloat,
    use_detail: jboolean,
    preview_to_source: JFloatArray,
    live: jboolean,
) -> jint {
    const EXACT: jint = 0;
    const LIVE: jint = 1;
    const STOPPED: jint = 2;
    call(env, |env| {
        let edit = if edit.is_null() {
            Edit::default()
        } else {
            parse_edit(env, &edit)?
        };
        let preview_to_source = if preview_to_source.is_null() {
            None
        } else {
            let mut matrix = [0.0; 9];
            env.get_float_array_region(&preview_to_source, 0, &mut matrix)
                .map_err(|error| error.to_string())?;
            if !matrix.iter().all(|value| value.is_finite()) {
                return Err("Invalid crop transform".into());
            }
            Some(matrix)
        };
        with_engine(handle, |engine| {
            if ![x, y, scale].iter().all(|v| v.is_finite()) || scale <= 0.0 {
                return Err("Invalid preview settings".into());
            }
            engine.gpu.interruptible.set(live == 0);
            let drawn = engine.draw(Frame {
                edit,
                compare: compare != 0,
                center: [x, y],
                scale,
                use_detail: use_detail != 0,
                preview_to_source,
                live: live != 0,
            });
            engine.gpu.interruptible.set(false);
            // An approximate frame means a slider is moving; a stopped one, that it moved again.
            engine.gpu.raise_clock(match &drawn {
                Ok(live) => *live,
                Err(error) => error == INTERRUPTED,
            });
            match drawn {
                Ok(true) => Ok(LIVE),
                Ok(false) => Ok(EXACT),
                Err(error) if error == INTERRUPTED => Ok(STOPPED),
                Err(error) => Err(error),
            }
        })
    })
}

/// Lets the GPU clock drop again if a slider stopped without an exact draw after it.
#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_relax(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    call(env, |_| {
        with_engine(handle, |engine| {
            engine.gpu.raise_clock(false);
            Ok(())
        })
    });
}

/// Called from any thread. Stops a refining draw at its next stage, or allows the next one to run.
#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_interrupt(
    _env: JNIEnv,
    _class: JClass,
    stop: jboolean,
) {
    INTERRUPT.store(stop != 0, std::sync::atomic::Ordering::SeqCst);
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_close(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    call(env, |_| {
        if handle != 0 {
            // Kotlin transfers its only handle here after all queued work.
            drop(unsafe { Box::from_raw(handle as *mut Engine) });
        }
        Ok(())
    });
}

fn parse_edit(env: &JNIEnv, edit: &JFloatArray) -> Result<Edit, String> {
    AndroidEdit::decode(&float_array(env, edit)?)
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_filmStocks(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    call(env, |env| {
        let stocks = serde_json::to_string(grainlegit::negative_stocks())
            .map_err(|error| error.to_string())?;
        env.new_string(stocks)
            .map(|result| result.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_padding(
    env: JNIEnv,
    _class: JClass,
    edit: JFloatArray,
    width: jint,
    height: jint,
) -> jint {
    call(env, |env| {
        let edit = parse_edit(env, &edit)?;
        if width <= 0 || height <= 0 {
            return Err("Invalid photo size".into());
        }
        Ok(edit.padding([width as u32, height as u32])? as jint)
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_autoGrainSize(
    env: JNIEnv,
    _class: JClass,
    edit: JFloatArray,
    width: jint,
    height: jint,
) -> jfloat {
    call(env, |env| {
        let edit = parse_edit(env, &edit)?;
        if width <= 0 || height <= 0 {
            return Err("Invalid photo size".into());
        }
        Ok(crate::emulsion::auto_grain_size(width as u32, height as u32, &edit.film) as jfloat)
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_fitPreview(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    seed: jlong,
    edit: JFloatArray,
) -> jni::sys::jbyteArray {
    call(env, |env| {
        let edit = parse_edit(env, &edit)?;
        let pixels = with_engine(handle, |engine| {
            let gpu = &engine.gpu;
            let mut fields = unsafe { env.unsafe_clone() };
            let token = fields
                .get_field(&tile, "token", "J")
                .and_then(|field| field.j())
                .map_err(|e| e.to_string())?;
            let (source, gain) = match &engine.stock_source {
                Some((previous, prepared)) if *previous == token => prepared.clone(),
                _ => {
                    let prepared = (
                        prepare_source(env, gpu, &tile)?,
                        prepare_gain(env, gpu, &tile)?,
                    );
                    engine.stock_source = Some((token, prepared.clone()));
                    prepared
                }
            };
            let mut image = gpu.image(source, [0, 0]);
            image.gain = gain;
            let size = [image.extent.width, image.extent.height];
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
            gpu.read_rgb(
                &mut image,
                &edit,
                size,
                seed as u64,
                [0, 0, size[0], size[1]],
                light.as_ref(),
            )
        })?;
        env.byte_array_from_slice(&pixels)
            .map(|result| result.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_prepareExportLens(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    edit: JFloatArray,
) {
    call(env, |env| {
        with_engine(handle, |engine| {
            engine.export_lens = None;
            if tile.is_null() {
                return Ok(());
            }
            let edit = parse_edit(env, &edit)?;
            if edit.needs_light() {
                let source = prepare_image(env, &engine.gpu, &tile, [0, 0])?;
                let mut encoder = engine
                    .gpu
                    .device
                    .create_command_encoder(&Default::default());
                engine.export_lens = Some(engine.gpu.prepare_lens_light(
                    &mut encoder,
                    &source,
                    &edit.adjust,
                    edit.film.film_model,
                ));
                engine.gpu.queue.submit([encoder.finish()]);
            }
            Ok(())
        })
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_exportTile(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    x: jint,
    y: jint,
    left: jint,
    top: jint,
    width: jint,
    height: jint,
    frame_width: jint,
    frame_height: jint,
    seed: jlong,
    edit: JFloatArray,
    grain_residual: jboolean,
) -> jni::sys::jbyteArray {
    call(env, |env| {
        let edit = parse_edit(env, &edit)?;
        let pixels = with_engine(handle, |engine| {
            let mut image = prepare_image(env, &engine.gpu, &tile, [x as u32, y as u32])?;
            let frame = [frame_width as u32, frame_height as u32];
            let region = [left as u32, top as u32, width as u32, height as u32];
            if grain_residual != 0 {
                engine
                    .gpu
                    .read_grain_residual(&mut image, &edit, frame, seed as u64, region)
            } else {
                engine.gpu.read_rgb(
                    &mut image,
                    &edit,
                    frame,
                    seed as u64,
                    region,
                    engine.export_lens.as_ref(),
                )
            }
        })?;
        env.byte_array_from_slice(&pixels)
            .map(|result| result.into_raw())
            .map_err(|error| error.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_readSource(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
    target: JByteBuffer,
) -> jni::sys::jintArray {
    call(env, |env| {
        let rgb = with_engine(handle, |engine| read_source(&engine.gpu, env, &tile))?;
        if target.is_null() {
            let argb: Vec<_> = rgb.chunks_exact(3).map(argb_pixel).collect();
            Ok(int_array(env, &argb)?.into_raw())
        } else {
            let bytes = env
                .get_direct_buffer_capacity(&target)
                .map_err(|e| e.to_string())?;
            if bytes != rgb.len() / 3 * 4 {
                return Err("Invalid source transfer buffer size".into());
            }
            let pointer = env
                .get_direct_buffer_address(&target)
                .map_err(|e| e.to_string())?;
            // Kotlin owns this direct buffer. The renderer worker is its only writer.
            let output = unsafe { std::slice::from_raw_parts_mut(pointer, bytes) };
            for (pixel, destination) in rgb.chunks_exact(3).zip(output.chunks_exact_mut(4)) {
                destination.copy_from_slice(&argb_pixel(pixel).to_ne_bytes());
            }
            Ok(std::ptr::null_mut())
        }
    })
}

fn argb_pixel(pixel: &[u8]) -> i32 {
    i32::from_be_bytes([255, pixel[0], pixel[1], pixel[2]])
}

fn int_array<'local>(env: &JNIEnv<'local>, values: &[i32]) -> Result<JIntArray<'local>, String> {
    let array = env
        .new_int_array(values.len() as jint)
        .map_err(|e| e.to_string())?;
    env.set_int_array_region(&array, 0, values)
        .map_err(|e| e.to_string())?;
    Ok(array)
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_refine(
    env: JNIEnv,
    _class: JClass,
    context: JByteBuffer,
    fill: JIntArray,
    hole: JBooleanArray,
    alpha: JFloatArray,
    bounds: JIntArray,
    n: jint,
    unit: jfloat,
    seed: jint,
) -> jobject {
    call(env, |env| {
        let side = 512usize * usize::try_from(n).unwrap_or_default().min(6);
        let expected = 512 * 512;
        if !(1..=6).contains(&n)
            || env
                .get_direct_buffer_capacity(&context)
                .map_err(|e| e.to_string())?
                != side * side * 4
            || env.get_array_length(&fill).map_err(|e| e.to_string())? != expected
            || env.get_array_length(&hole).map_err(|e| e.to_string())? != expected
            || env.get_array_length(&alpha).map_err(|e| e.to_string())? != expected
            || env.get_array_length(&bounds).map_err(|e| e.to_string())? != 4
        {
            return Err("Invalid retouch refinement inputs".into());
        }
        let pointer = env
            .get_direct_buffer_address(&context)
            .map_err(|e| e.to_string())?
            .cast::<i32>();
        if !pointer.is_aligned() {
            return Err("Unaligned retouch refinement buffer".into());
        }
        // The queue has finished reading the GPU before handing the buffer to the refinement worker.
        let context = unsafe { std::slice::from_raw_parts(pointer, side * side) };
        let mut rgb = vec![0; expected as usize];
        let mut mask = vec![0; expected as usize];
        let mut coverage = vec![0.0; expected as usize];
        let mut patch = [0; 4];
        env.get_int_array_region(&fill, 0, &mut rgb)
            .map_err(|e| e.to_string())?;
        env.get_boolean_array_region(&hole, 0, &mut mask)
            .map_err(|e| e.to_string())?;
        env.get_float_array_region(&alpha, 0, &mut coverage)
            .map_err(|e| e.to_string())?;
        env.get_int_array_region(&bounds, 0, &mut patch)
            .map_err(|e| e.to_string())?;
        let result = detail::refine(
            context,
            &rgb,
            &mask,
            &coverage,
            patch.map(|v| v as usize),
            n as usize,
            unit,
            seed,
        )?;
        let detail = match result.detail {
            Some(pixels) => JObject::from(int_array(env, &pixels)?),
            None => JObject::null(),
        };
        let grain = if let Some(parameters) = result.grain {
            let array = env
                .new_float_array(parameters.len() as jint)
                .map_err(|e| e.to_string())?;
            env.set_float_array_region(&array, 0, &parameters)
                .map_err(|e| e.to_string())?;
            JObject::from(array)
        } else {
            JObject::null()
        };
        use jni::objects::JValue;
        let mut env = unsafe { env.unsafe_clone() };
        let result = env
            .new_object(
                "dev/grainlegit/editor/NativeRefinement",
                "([I[F)V",
                &[JValue::Object(&detail), JValue::Object(&grain)],
            )
            .map_err(|e| e.to_string())?;
        Ok(result.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_sampleBalance(
    env: JNIEnv,
    _class: JClass,
    handle: jlong,
    tile: JObject,
) -> jni::sys::jfloatArray {
    call(env, |env| {
        let result = with_engine(handle, |engine| {
            source::white_balance(&read_source(&engine.gpu, env, &tile)?)
        })?;
        let array = env
            .new_float_array(result.len() as jint)
            .map_err(|error| error.to_string())?;
        env.set_float_array_region(&array, 0, &result)
            .map_err(|error| error.to_string())?;
        Ok(array.into_raw())
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_grainlegit_editor_NativeRenderer_encodeJpeg<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
    raw: JString<'a>,
    output: JString<'a>,
    width: jint,
    height: jint,
    cancel: JObject<'a>,
) {
    call(env, |env| {
        let mut paths = unsafe { env.unsafe_clone() };
        let input = paths.get_string(&raw).map_err(|error| error.to_string())?;
        let output = paths
            .get_string(&output)
            .map_err(|error| error.to_string())?;
        let env = std::cell::RefCell::new(unsafe { env.unsafe_clone() });
        let cancelled = || {
            env.borrow_mut()
                .call_method(&cancel, "get", "()Z", &[])
                .and_then(|value| value.z())
                .unwrap_or(true)
        };
        crate::jpeg::encode(
            input.to_string_lossy().as_ref().as_ref(),
            output.to_string_lossy().as_ref().as_ref(),
            width as u32,
            height as u32,
            None,
            &cancelled,
        )
    });
}
