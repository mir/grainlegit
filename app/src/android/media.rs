//! Android's photo library and system dialogs, through its Java interface.

use crate::capture;
use crate::gallery::{Access, Shot, square};
use crate::haptics::Haptic;
use crate::photo::upright;
use android_activity::AndroidApp;
use grainlegit_renderer::Gain;
use jni::objects::{GlobalRef, JFloatArray, JObject, JValue};
use jni::{AttachGuard, JNIEnv, JavaVM};
use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const IMAGES: &str = "content://media/external/images/media";
const DAY: i64 = 86_400_000;

type Result<T> = std::result::Result<T, String>;
type Java<T> = jni::errors::Result<T>;

pub fn uri(id: i64) -> String {
    format!("{IMAGES}/{id}")
}

/// The photo that a [uri] names.
pub fn id(uri: &str) -> Option<i64> {
    uri.strip_prefix(IMAGES)?.strip_prefix('/')?.parse().ok()
}

/// The activity, for use from any thread.
#[derive(Clone)]
pub struct Android {
    vm: Arc<JavaVM>,
    activity: GlobalRef,
}

/// AndroidBitmapInfo of <android/bitmap.h>.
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
unsafe extern "C" {
    fn AndroidBitmap_getInfo(
        env: *mut jni::sys::JNIEnv,
        bitmap: jni::sys::jobject,
        info: *mut BitmapInfo,
    ) -> c_int;
    fn AndroidBitmap_lockPixels(
        env: *mut jni::sys::JNIEnv,
        bitmap: jni::sys::jobject,
        pixels: *mut *mut c_void,
    ) -> c_int;
    fn AndroidBitmap_unlockPixels(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject) -> c_int;
}

/// Pictures in files, with colours multiplied by their alpha in memory.
pub mod png {
    pub use super::super::decoder::decode;
    use super::*;

    type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> bool;

    #[link(name = "jnigraphics")]
    unsafe extern "C" {
        fn AndroidBitmap_compress(
            info: *const BitmapInfo,
            space: i32,
            pixels: *const c_void,
            format: i32,
            quality: i32,
            context: *mut c_void,
            write: Write,
        ) -> c_int;
    }

    unsafe extern "C" fn write(context: *mut c_void, data: *const c_void, size: usize) -> bool {
        // `encode` passes these.
        let file = unsafe { &mut *context.cast::<Vec<u8>>() };
        file.extend(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) });
        true
    }

    pub fn encode(extent: [u32; 2], rgba: &[u8]) -> Result<Vec<u8>> {
        const RGBA_8888: i32 = 1;
        const SRGB: i32 = 142_671_872;
        const PNG: i32 = 1;
        let info = BitmapInfo {
            width: extent[0],
            height: extent[1],
            stride: extent[0] * 4,
            format: RGBA_8888,
            // Multiplied by alpha.
            flags: 0,
        };
        if rgba.len() != info.stride as usize * extent[1] as usize {
            return Err("The picture has the wrong size".into());
        }
        let mut file = Vec::new();
        let context = (&raw mut file).cast();
        let pixels = rgba.as_ptr().cast();
        let status =
            unsafe { AndroidBitmap_compress(&info, SRGB, pixels, PNG, 100, context, write) };
        match status {
            0 => Ok(file),
            _ => Err(format!("Android could not store a picture ({status})")),
        }
    }
}

fn object<'a>(env: &mut JNIEnv<'a>, on: &JObject, name: &str, class: &str) -> Java<JObject<'a>> {
    env.call_method(on, name, format!("()L{class};"), &[])?.l()
}

fn resolver<'a>(env: &mut JNIEnv<'a>, activity: &JObject) -> Java<JObject<'a>> {
    let class = "android/content/ContentResolver";
    object(env, activity, "getContentResolver", class)
}

fn parse_uri<'a>(env: &mut JNIEnv<'a>, uri: &str) -> Java<JObject<'a>> {
    let text = env.new_string(uri)?;
    let signature = "(Ljava/lang/String;)Landroid/net/Uri;";
    env.call_static_method("android/net/Uri", "parse", signature, &[(&text).into()])?
        .l()
}

fn strings<'a>(env: &mut JNIEnv<'a>, values: &[&str]) -> Java<JObject<'a>> {
    let class = "java/lang/String";
    let array = env.new_object_array(values.len() as i32, class, JObject::null())?;
    for (index, value) in (0..).zip(values) {
        let value = env.new_string(value)?;
        env.set_object_array_element(&array, index, value)?;
    }
    Ok(array.into())
}

/// Text and whole numbers for a row of the library.
fn values<'a>(
    env: &mut JNIEnv<'a>,
    texts: &[(&str, &str)],
    pending: Option<i32>,
) -> Java<JObject<'a>> {
    let values = env.new_object("android/content/ContentValues", "()V", &[])?;
    for (name, value) in texts {
        let [name, value] = [env.new_string(name)?, env.new_string(value)?];
        let signature = "(Ljava/lang/String;Ljava/lang/String;)V";
        env.call_method(
            &values,
            "put",
            signature,
            &[(&name).into(), (&value).into()],
        )?;
    }
    let Some(pending) = pending else {
        return Ok(values);
    };
    let name = env.new_string("is_pending")?;
    let pending = env.new_object("java/lang/Integer", "(I)V", &[pending.into()])?;
    let signature = "(Ljava/lang/String;Ljava/lang/Integer;)V";
    let arguments = [(&name).into(), (&pending).into()];
    env.call_method(&values, "put", signature, &arguments)?;
    Ok(values)
}

fn delete(env: &mut JNIEnv, activity: &JObject, uri: &str) -> Java<()> {
    let resolver = resolver(env, activity)?;
    let uri = parse_uri(env, uri)?;
    let none = JObject::null();
    let signature = "(Landroid/net/Uri;Ljava/lang/String;[Ljava/lang/String;)I";
    let arguments = [(&uri).into(), (&none).into(), (&none).into()];
    env.call_method(resolver, "delete", signature, &arguments)?;
    Ok(())
}

/// Copies the pixels out of a bitmap of any kind, and frees it.
fn pixels(env: &mut JNIEnv, bitmap: &JObject) -> Java<(Vec<u8>, [u32; 2])> {
    // Hardware bitmaps and other formats have no plain pixels.
    let config = env
        .get_static_field(
            "android/graphics/Bitmap$Config",
            "ARGB_8888",
            "Landroid/graphics/Bitmap$Config;",
        )?
        .l()?;
    let signature = "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;";
    let arguments = [(&config).into(), false.into()];
    let copy = env
        .call_method(bitmap, "copy", signature, &arguments)?
        .l()?;
    env.call_method(bitmap, "recycle", "()V", &[])?;
    let (raw, object) = (env.get_raw(), copy.as_raw());
    let mut info = BitmapInfo::default();
    let mut pixels = std::ptr::null_mut();
    let mut rgba = Vec::new();
    unsafe {
        if AndroidBitmap_getInfo(raw, object, &mut info) == 0
            && AndroidBitmap_lockPixels(raw, object, &mut pixels) == 0
        {
            for row in 0..info.height {
                let row = pixels.cast::<u8>().add(row as usize * info.stride as usize);
                let row = std::slice::from_raw_parts(row, info.width as usize * 4);
                rgba.extend_from_slice(row);
            }
            AndroidBitmap_unlockPixels(raw, object);
        }
    }
    env.call_method(&copy, "recycle", "()V", &[])?;
    Ok((rgba, [info.width, info.height]))
}

/// A list of the addresses of photos.
fn uris<'a>(env: &mut JNIEnv<'a>, ids: &[i64]) -> Java<JObject<'a>> {
    let list = env.new_object("java/util/ArrayList", "()V", &[])?;
    for id in ids {
        env.with_local_frame(8, |env| -> Java<()> {
            let uri = parse_uri(env, &uri(*id))?;
            let signature = "(Ljava/lang/Object;)Z";
            env.call_method(&list, "add", signature, &[(&uri).into()])?;
            Ok(())
        })?;
    }
    Ok(list)
}

/// What a photo file says about itself. This moves the position in the file.
fn exif<'a>(env: &mut JNIEnv<'a>, file: &File) -> Java<JObject<'a>> {
    let class = "android/os/ParcelFileDescriptor";
    let signature = "(I)Landroid/os/ParcelFileDescriptor;";
    let arguments = [file.as_raw_fd().into()];
    let owner = env
        .call_static_method(class, "fromFd", signature, &arguments)?
        .l()?;
    let descriptor = object(env, &owner, "getFileDescriptor", "java/io/FileDescriptor")?;
    let class = "android/media/ExifInterface";
    let signature = "(Ljava/io/FileDescriptor;)V";
    let exif = env.new_object(class, signature, &[(&descriptor).into()])?;
    env.call_method(&owner, "close", "()V", &[])?;
    Ok(exif)
}

/// How far the phone's clock was from UTC at a time, in milliseconds.
fn offset(env: &mut JNIEnv, time: i64) -> Java<i64> {
    let class = "java/util/TimeZone";
    let signature = "()Ljava/util/TimeZone;";
    let zone = env
        .call_static_method(class, "getDefault", signature, &[])?
        .l()?;
    let offset = env.call_method(zone, "getOffset", "(J)I", &[time.into()])?;
    Ok(i64::from(offset.i()?))
}

fn write(mut target: File, source: &Path) -> Result<()> {
    let failed = |error: std::io::Error| format!("Could not write the photo: {error}");
    let mut source = File::open(source).map_err(failed)?;
    std::io::copy(&mut source, &mut target).map_err(failed)?;
    target.sync_all().map_err(failed)
}

impl Android {
    pub fn new(app: &AndroidApp) -> Result<Self> {
        // Both pointers are valid for as long as the app runs.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let vm = vm.map_err(|error| error.to_string())?;
        let activity = {
            let env = vm.attach_current_thread_permanently();
            let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
            env.and_then(|env| env.new_global_ref(activity))
        };
        Ok(Self {
            vm: Arc::new(vm),
            activity: activity.map_err(|error| error.to_string())?,
        })
    }

    /// Calls Java with the activity. `what` it was for goes into the error.
    pub fn call<T>(
        &self,
        what: &str,
        call: impl FnOnce(&mut JNIEnv, &JObject) -> Java<T>,
    ) -> Result<T> {
        let failed = |error: jni::errors::Error| format!("Android could not {what}: {error}");
        let mut env: AttachGuard = self.vm.attach_current_thread().map_err(failed)?;
        // The frame frees the local references, as these threads never return to Java.
        let result = env.with_local_frame(32, |env| call(env, &self.activity));
        if result.is_err() {
            // Otherwise the next call would fail too. This also logs the exception.
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        result.map_err(failed)
    }

    /// The folder with the app's native libraries.
    pub fn libraries(&self) -> Result<PathBuf> {
        let path = self.call("find its libraries", |env, activity| {
            let class = "android/content/pm/ApplicationInfo";
            let info = object(env, activity, "getApplicationInfo", class)?;
            let path = env.get_field(info, "nativeLibraryDir", "Ljava/lang/String;")?;
            let path = path.l()?.into();
            Ok(String::from(env.get_string(&path)?))
        })?;
        Ok(path.into())
    }

    /// A folder for files that backups should leave out.
    pub fn unsaved_folder(&self) -> Result<PathBuf> {
        let path = self.call("find its folder", |env, activity| {
            let folder = object(env, activity, "getNoBackupFilesDir", "java/io/File")?;
            let path = object(env, &folder, "getPath", "java/lang/String")?.into();
            Ok(String::from(env.get_string(&path)?))
        })?;
        Ok(path.into())
    }

    /// The model of the phone's main chip.
    pub fn chip(&self) -> Result<String> {
        self.call("name its chip", |env, _| {
            let kind = "Ljava/lang/String;";
            let chip = env.get_static_field("android/os/Build", "SOC_MODEL", kind)?;
            let chip = chip.l()?.into();
            Ok(env.get_string(&chip)?.into())
        })
    }

    /// Bytes that the app may still store in a folder.
    pub fn free_space(&self, folder: &Path) -> Result<u64> {
        let folder = folder.to_string_lossy();
        self.call("measure the free space", |env, _| {
            let folder = env.new_string(folder)?;
            let signature = "(Ljava/lang/String;)V";
            let folder = env.new_object("java/io/File", signature, &[(&folder).into()])?;
            let space = env.call_method(folder, "getUsableSpace", "()J", &[])?.j()?;
            Ok(space.max(0) as u64)
        })
    }

    /// Downloads a zip archive and hands on its files while they arrive. `take` gets the name of
    /// each one, then its bytes, and last no bytes; it returns whether it wants more.
    pub fn unzip(
        &self,
        url: &str,
        take: &mut dyn FnMut(Option<&str>, &[u8]) -> Result<bool>,
    ) -> Result<()> {
        const WAIT: i32 = 20_000;
        const PART: usize = 1 << 20;
        self.call("download the file", |env, _| {
            let url = env.new_string(url)?;
            let url = env.new_object("java/net/URL", "(Ljava/lang/String;)V", &[(&url).into()])?;
            let connection = object(env, &url, "openConnection", "java/net/URLConnection")?;
            env.call_method(&connection, "setConnectTimeout", "(I)V", &[WAIT.into()])?;
            env.call_method(&connection, "setReadTimeout", "(I)V", &[WAIT.into()])?;
            let status = env.call_method(&connection, "getResponseCode", "()I", &[])?;
            let status = status.i()?;
            if status != 200 {
                return Ok(Err(format!("The server answered with status {status}")));
            }
            let stream = object(env, &connection, "getInputStream", "java/io/InputStream")?;
            let class = "java/util/zip/ZipInputStream";
            let zip = env.new_object(class, "(Ljava/io/InputStream;)V", &[(&stream).into()])?;
            let buffer = env.new_byte_array(PART as i32)?;
            let mut bytes = vec![0_u8; PART];
            let mut run = |env: &mut JNIEnv| -> Java<Result<()>> {
                loop {
                    let entry = object(env, &zip, "getNextEntry", "java/util/zip/ZipEntry")?;
                    if entry.is_null() {
                        return Ok(Ok(()));
                    }
                    let name = object(env, &entry, "getName", "java/lang/String")?.into();
                    let name = String::from(env.get_string(&name)?);
                    if let Err(error) = take(Some(&name), &[]) {
                        return Ok(Err(error));
                    }
                    loop {
                        let arguments = [(&buffer).into()];
                        let count = env.call_method(&zip, "read", "([B)I", &arguments)?.i()?;
                        let count = count.max(0) as usize;
                        let part = bytemuck::cast_slice_mut(&mut bytes[..count]);
                        env.get_byte_array_region(&buffer, 0, part)?;
                        match take(None, &bytes[..count]) {
                            Ok(true) if count == 0 => break,
                            Ok(true) => {}
                            Ok(false) => return Ok(Ok(())),
                            Err(error) => return Ok(Err(error)),
                        }
                    }
                }
            };
            let result = run(env);
            if result.is_err() {
                // It is told below. Disconnecting would not work while it is pending.
                env.exception_describe()?;
                env.exception_clear()?;
            }
            env.call_method(&connection, "disconnect", "()V", &[])?;
            Ok(result.unwrap_or_else(|_| Err("The connection broke".into())))
        })?
    }

    /// Leaves the app like the Back gesture does elsewhere, and keeps it ready to return to.
    pub fn leave(&self) -> Result<()> {
        self.call("leave the app", |env, activity| {
            env.call_method(activity, "moveTaskToBack", "(Z)Z", &[true.into()])?;
            Ok(())
        })
    }

    /// Heights at the top and bottom that the status bar, camera and navigation bar cover. None
    /// until the window is laid out.
    pub fn insets(&self) -> Result<Option<[f32; 2]>> {
        self.call("measure the system bars", |env, activity| {
            let window = object(env, activity, "getWindow", "android/view/Window")?;
            let view = object(env, &window, "getDecorView", "android/view/View")?;
            let class = "android/view/WindowInsets";
            let insets = object(env, &view, "getRootWindowInsets", class)?;
            if insets.is_null() {
                return Ok(None);
            }
            let mut covered = 0;
            for kind in ["systemBars", "displayCutout"] {
                let class = "android/view/WindowInsets$Type";
                covered |= env.call_static_method(class, kind, "()I", &[])?.i()?;
            }
            let signature = "(I)Landroid/graphics/Insets;";
            let insets = env
                .call_method(&insets, "getInsets", signature, &[covered.into()])?
                .l()?;
            let top = env.get_field(&insets, "top", "I")?.i()?;
            let bottom = env.get_field(&insets, "bottom", "I")?.i()?;
            Ok(Some([top as f32, bottom as f32]))
        })
    }

    pub fn access(&self) -> Result<Access> {
        self.call("check the photo access", |env, activity| {
            for (permission, access) in [
                ("READ_MEDIA_IMAGES", Access::Full),
                ("READ_MEDIA_VISUAL_USER_SELECTED", Access::Partial),
            ] {
                let name = env.new_string(format!("android.permission.{permission}"))?;
                let signature = "(Ljava/lang/String;)I";
                let arguments = [(&name).into()];
                let status =
                    env.call_method(activity, "checkSelfPermission", signature, &arguments)?;
                if status.i()? == 0 {
                    return Ok(access);
                }
            }
            Ok(Access::None)
        })
    }

    /// Opens the system's question. The app resumes after the answer.
    pub fn ask_for_access(&self) -> Result<()> {
        self.call("ask for photo access", |env, activity| {
            let names = strings(
                env,
                &[
                    "android.permission.READ_MEDIA_IMAGES",
                    "android.permission.READ_MEDIA_VISUAL_USER_SELECTED",
                    "android.permission.ACCESS_MEDIA_LOCATION",
                ],
            )?;
            let signature = "([Ljava/lang/String;I)V";
            let arguments = [(&names).into(), 1.into()];
            env.call_method(activity, "requestPermissions", signature, &arguments)?;
            Ok(())
        })
    }

    /// Every photo that the app may see, the latest first, and today's day.
    pub fn photos(&self) -> Result<(Vec<Shot>, i64)> {
        self.call("read the photo library", |env, activity| {
            let zone = env
                .call_static_method(
                    "java/util/TimeZone",
                    "getDefault",
                    "()Ljava/util/TimeZone;",
                    &[],
                )?
                .l()?;
            let day = |env: &mut JNIEnv, time: i64| -> Java<i64> {
                let offset = env.call_method(&zone, "getOffset", "(J)I", &[time.into()])?;
                Ok((time + i64::from(offset.i()?)).div_euclid(DAY))
            };
            let resolver = resolver(env, activity)?;
            let uri = parse_uri(env, IMAGES)?;
            let columns = strings(env, &["_id", "datetaken", "date_modified"])?;
            let none = JObject::null();
            let cursor = env
                .call_method(
                    &resolver,
                    "query",
                    "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;\
                     Ljava/lang/String;)Landroid/database/Cursor;",
                    &[
                        (&uri).into(),
                        (&columns).into(),
                        (&none).into(),
                        (&none).into(),
                        (&none).into(),
                    ],
                )?
                .l()?;
            let mut photos = Vec::new();
            if !cursor.is_null() {
                let mut read = || -> Java<()> {
                    while env.call_method(&cursor, "moveToNext", "()Z", &[])?.z()? {
                        let mut number = |column: i32| -> Java<i64> {
                            env.call_method(&cursor, "getLong", "(I)J", &[column.into()])?
                                .j()
                        };
                        let id = number(0)?;
                        // Missing times read as zero.
                        let taken = match number(1)? {
                            0 => number(2)? * 1000,
                            taken => taken,
                        };
                        photos.push((taken, id));
                    }
                    Ok(())
                };
                let result = read();
                if result.is_ok() {
                    env.call_method(&cursor, "close", "()V", &[])?;
                }
                result?;
            }
            photos.sort_unstable_by(|a, b| b.cmp(a));
            let shots: Java<Vec<_>> = photos
                .into_iter()
                .map(|(taken, id)| {
                    let day = day(env, taken)?;
                    Ok(Shot { id, day })
                })
                .collect();
            let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            Ok((shots?, day(env, now.as_millis() as i64)?))
        })
    }

    /// A number that grows whenever the library changes.
    pub fn generation(&self) -> Result<i64> {
        self.call("check the photo library", |env, activity| {
            let volume = env.new_string("external_primary")?;
            let signature = "(Landroid/content/Context;Ljava/lang/String;)J";
            let class = "android/provider/MediaStore";
            let arguments = [activity.into(), (&volume).into()];
            env.call_static_method(class, "getGeneration", signature, &arguments)?
                .j()
        })
    }

    /// Latitude and longitude where a photo was taken, if it says so.
    pub fn location(&self, id: i64) -> Result<Option<[f64; 2]>> {
        let file = self.original(id)?;
        self.call("read where a photo was taken", |env, _| {
            let exif = exif(env, &file)?;
            let place = env.new_float_array(2)?;
            let found = env.call_method(exif, "getLatLong", "([F)Z", &[(&place).into()])?;
            let mut values = [0.0; 2];
            env.get_float_array_region(&place, 0, &mut values)?;
            Ok(found.z()?.then(|| values.map(f64::from)))
        })
    }

    /// Country and city of a place, from the system. Takes a while.
    pub fn place(&self, [latitude, longitude]: [f64; 2]) -> Result<Option<String>> {
        self.call("name a place", |env, activity| {
            let class = "android/location/Geocoder";
            if !env
                .call_static_method(class, "isPresent", "()Z", &[])?
                .z()?
            {
                return Ok(None);
            }
            let signature = "(Landroid/content/Context;)V";
            let geocoder = env.new_object(class, signature, &[activity.into()])?;
            let signature = "(DDI)Ljava/util/List;";
            let arguments = [latitude.into(), longitude.into(), 1.into()];
            let list = env.call_method(geocoder, "getFromLocation", signature, &arguments)?;
            let list = list.l()?;
            if list.is_null() || env.call_method(&list, "isEmpty", "()Z", &[])?.z()? {
                return Ok(None);
            }
            let signature = "(I)Ljava/lang/Object;";
            let address = env.call_method(&list, "get", signature, &[0.into()])?.l()?;
            let mut part = |name: &str| -> Java<Option<String>> {
                let text = object(env, &address, name, "java/lang/String")?;
                if text.is_null() {
                    return Ok(None);
                }
                Ok(Some(String::from(env.get_string(&text.into())?)))
            };
            let country = part("getCountryName")?;
            let mut city = None;
            for name in ["getLocality", "getSubAdminArea", "getAdminArea"] {
                if city.is_none() {
                    city = part(name)?;
                }
            }
            if city == country {
                city = None;
            }
            let parts: Vec<String> = country.into_iter().chain(city).collect();
            Ok(Some(parts.join(", ")).filter(|name| !name.trim().is_empty()))
        })
    }

    fn descriptor(&self, uri: &str, mode: &str) -> Result<File> {
        let descriptor = self.call("open the photo", |env, activity| {
            let resolver = resolver(env, activity)?;
            let uri = parse_uri(env, uri)?;
            let mode = env.new_string(mode)?;
            let file = env
                .call_method(
                    resolver,
                    "openFileDescriptor",
                    "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",
                    &[(&uri).into(), (&mode).into()],
                )?
                .l()?;
            env.call_method(file, "detachFd", "()I", &[])?.i()
        })?;
        // It was detached, so nothing else closes it.
        Ok(unsafe { File::from_raw_fd(descriptor) })
    }

    pub fn open(&self, id: i64) -> Result<File> {
        self.descriptor(&uri(id), "r")
    }

    /// The system's small version of a photo, as a [square].
    pub fn picture(&self, id: i64) -> Result<Vec<u8>> {
        let (rgba, size) = self.call("load a small picture", |env, activity| {
            const SMALL: i32 = 512;
            let resolver = resolver(env, activity)?;
            let uri = parse_uri(env, &uri(id))?;
            let size =
                env.new_object("android/util/Size", "(II)V", &[SMALL.into(), SMALL.into()])?;
            let none = JObject::null();
            let bitmap = env
                .call_method(
                    resolver,
                    "loadThumbnail",
                    "(Landroid/net/Uri;Landroid/util/Size;Landroid/os/CancellationSignal;)\
                     Landroid/graphics/Bitmap;",
                    &[(&uri).into(), (&size).into(), (&none).into()],
                )?
                .l()?;
            pixels(env, &bitmap)
        })?;
        if rgba.is_empty() {
            return Err("Android gave an empty picture".into());
        }
        Ok(square(&rgba, size))
    }

    /// The gain map of an HDR photo, upright like the photo of this size.
    pub fn gain(&self, mut file: File, size: [u32; 2]) -> Result<Option<Gain>> {
        // Decoding a smaller photo shrinks its gain map too, below what an export needs.
        const EDGE: u32 = 3500;
        let mut sample = 1;
        while size[0].max(size[1]) / (2 * sample) >= EDGE {
            sample *= 2;
        }
        self.call("read the gain map", |env, _| {
            let class = "android/os/ParcelFileDescriptor";
            let signature = "(I)Landroid/os/ParcelFileDescriptor;";
            let arguments = [file.as_raw_fd().into()];
            let owner = env
                .call_static_method(class, "fromFd", signature, &arguments)?
                .l()?;
            let descriptor = object(env, &owner, "getFileDescriptor", "java/io/FileDescriptor")?;
            let class = "android/media/ExifInterface";
            let exif = env.new_object(
                class,
                "(Ljava/io/FileDescriptor;)V",
                &[(&descriptor).into()],
            );
            let orientation = match exif {
                Ok(exif) => {
                    let name = env.new_string("Orientation")?;
                    let arguments = [(&name).into(), 1.into()];
                    let signature = "(Ljava/lang/String;I)I";
                    env.call_method(exif, "getAttributeInt", signature, &arguments)?
                        .i()?
                }
                Err(_) => {
                    env.exception_clear()?;
                    1
                }
            };
            // Reading the orientation moved the position.
            let _ = file.seek(SeekFrom::Start(0));
            let class = "android/graphics/BitmapFactory$Options";
            let options = env.new_object(class, "()V", &[])?;
            env.set_field(&options, "inSampleSize", "I", (sample as i32).into())?;
            let none = JObject::null();
            let whole = env
                .call_static_method(
                    "android/graphics/BitmapFactory",
                    "decodeFileDescriptor",
                    "(Ljava/io/FileDescriptor;Landroid/graphics/Rect;\
                     Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;",
                    &[(&descriptor).into(), (&none).into(), (&options).into()],
                )?
                .l()?;
            env.call_method(&owner, "close", "()V", &[])?;
            if whole.is_null() {
                return Ok(None);
            }
            let gain = object(env, &whole, "getGainmap", "android/graphics/Gainmap")?;
            if gain.is_null() {
                env.call_method(&whole, "recycle", "()V", &[])?;
                return Ok(None);
            }
            let direction = env.call_method(&gain, "getGainmapDirection", "()I", &[])?;
            let direction = direction.i()?;
            let mut ratios = [0.0; 9];
            let names = ["getRatioMin", "getRatioMax", "getGamma"];
            for (name, values) in names.into_iter().zip(ratios.chunks_exact_mut(3)) {
                let array = env.call_method(&gain, name, "()[F", &[])?.l()?;
                env.get_float_array_region(JFloatArray::from(array), 0, values)?;
            }
            let map = object(env, &gain, "getGainmapContents", "android/graphics/Bitmap")?;
            let config = object(env, &map, "getConfig", "android/graphics/Bitmap$Config")?;
            let config = object(env, &config, "name", "java/lang/String")?.into();
            let single = env.get_string(&config)?.to_bytes() == b"ALPHA_8";
            let (mut rgba, extent) = pixels(env, &map)?;
            env.call_method(&whole, "recycle", "()V", &[])?;
            for pixel in rgba.chunks_exact_mut(4) {
                // Maps with one channel keep it in alpha.
                let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
                let color = if single { [a; 3] } else { [r, g, b] };
                pixel.copy_from_slice(&[color[0], color[1], color[2], 255]);
            }
            // Only maps that brighten the photo say what was above its white.
            let valid = ratios.iter().all(|ratio| ratio.is_finite() && *ratio > 0.0);
            let brightens = direction == 0 && ratios[3..6].iter().any(|ratio| *ratio > 1.0);
            Ok((valid && brightens && !rgba.is_empty()).then(|| {
                let (extent, rgba) = upright(extent, &rgba, orientation);
                Gain {
                    extent,
                    rgba,
                    ratios,
                }
            }))
        })
    }

    /// Adds a JPEG to Pictures/Grainlegit, and returns the new photo.
    pub fn add(&self, jpeg: &Path) -> Result<i64> {
        let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let name = format!("Grainlegit_{}.jpg", time.as_millis());
        let uri = self.call("create the exported photo", |env, activity| {
            let texts = [
                ("_display_name", name.as_str()),
                ("mime_type", "image/jpeg"),
                ("relative_path", "Pictures/Grainlegit"),
            ];
            // Others see it only once it is complete.
            let values = values(env, &texts, Some(1))?;
            let resolver = resolver(env, activity)?;
            let images = parse_uri(env, IMAGES)?;
            let signature = "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;";
            let arguments = [(&images).into(), (&values).into()];
            let uri = env
                .call_method(resolver, "insert", signature, &arguments)?
                .l()?;
            if uri.is_null() {
                return Err(jni::errors::Error::NullPtr("insert"));
            }
            let text = env.call_method(uri, "toString", "()Ljava/lang/String;", &[])?;
            let text = text.l()?.into();
            Ok(String::from(env.get_string(&text)?))
        })?;
        let written = self.fill(&uri, jpeg);
        if written.is_err() {
            let _ = self.call("remove the unfinished photo", |env, activity| {
                delete(env, activity, &uri)
            });
        }
        written?;
        let number = uri.rsplit('/').next().and_then(|id| id.parse().ok());
        number.ok_or_else(|| format!("Unexpected address {uri}"))
    }

    fn fill(&self, uri: &str, jpeg: &Path) -> Result<()> {
        write(self.descriptor(uri, "w")?, jpeg)?;
        self.update(uri, &[], Some(0), "publish the exported photo")
    }

    /// Changes a row of the library. `what` it was for goes into the error.
    fn update(
        &self,
        uri: &str,
        texts: &[(&str, &str)],
        pending: Option<i32>,
        what: &str,
    ) -> Result<()> {
        let count = self.call(what, |env, activity| {
            let values = values(env, texts, pending)?;
            let resolver = resolver(env, activity)?;
            let uri = parse_uri(env, uri)?;
            let none = JObject::null();
            env.call_method(
                resolver,
                "update",
                "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;\
                 [Ljava/lang/String;)I",
                &[
                    (&uri).into(),
                    (&values).into(),
                    (&none).into(),
                    (&none).into(),
                ],
            )?
            .i()
        })?;
        match count {
            1 => Ok(()),
            _ => Err(format!("Android could not {what}")),
        }
    }

    /// The photo with its location, which Android otherwise strips, where the app may read that.
    fn original(&self, id: i64) -> Result<File> {
        let uri = uri(id);
        let whole = self.call("find the original photo", |env, _| {
            let uri = parse_uri(env, &uri)?;
            let signature = "(Landroid/net/Uri;)Landroid/net/Uri;";
            let class = "android/provider/MediaStore";
            let arguments = [(&uri).into()];
            let uri = env.call_static_method(class, "setRequireOriginal", signature, &arguments)?;
            let text = env.call_method(uri.l()?, "toString", "()Ljava/lang/String;", &[])?;
            let text = text.l()?.into();
            Ok(String::from(env.get_string(&text)?))
        })?;
        self.descriptor(&whole, "r")
            .or_else(|_| self.descriptor(&uri, "r"))
    }

    /// Whether the app may write over a photo.
    pub fn writable(&self, id: i64) -> bool {
        self.descriptor(&uri(id), "rw").is_ok()
    }

    /// Name, type and time of a photo, as the gallery shows them.
    fn row(&self, id: i64) -> Result<(String, String, i64)> {
        self.call("find the original photo", |env, activity| {
            let resolver = resolver(env, activity)?;
            let uri = parse_uri(env, &uri(id))?;
            let names = ["_display_name", "mime_type", "datetaken", "date_modified"];
            let columns = strings(env, &names)?;
            let none = JObject::null();
            let cursor = env
                .call_method(
                    &resolver,
                    "query",
                    "(Landroid/net/Uri;[Ljava/lang/String;Landroid/os/Bundle;\
                     Landroid/os/CancellationSignal;)Landroid/database/Cursor;",
                    &[
                        (&uri).into(),
                        (&columns).into(),
                        (&none).into(),
                        (&none).into(),
                    ],
                )?
                .l()?;
            if cursor.is_null() || !env.call_method(&cursor, "moveToFirst", "()Z", &[])?.z()? {
                return Err(jni::errors::Error::NullPtr("the photo is gone"));
            }
            let mut text = |column: i32| -> Java<String> {
                let signature = "(I)Ljava/lang/String;";
                let text = env.call_method(&cursor, "getString", signature, &[column.into()])?;
                let text = text.l()?.into();
                Ok(String::from(env.get_string(&text)?))
            };
            let (name, mime) = (text(0)?, text(1)?);
            let mut number = |column: i32| -> Java<i64> {
                env.call_method(&cursor, "getLong", "(I)J", &[column.into()])?
                    .j()
            };
            let time = match number(2)? {
                0 => number(3)? * 1000,
                taken => taken,
            };
            env.call_method(&cursor, "close", "()V", &[])?;
            Ok((name, mime, time))
        })
    }

    /// Copies the date, place and camera settings of a photo to the JPEG that will replace it, so
    /// that it keeps its spot in the gallery.
    pub fn keep_details(&self, id: i64, jpeg: &Path) -> Result<()> {
        let source = self.original(id)?;
        let (_, _, time) = self.row(id)?;
        let path = jpeg.to_str().ok_or("The export has no name")?;
        self.call("copy the details of the photo", |env, _| {
            const READ: &str = "(Ljava/lang/String;)Ljava/lang/String;";
            const WRITE: &str = "(Ljava/lang/String;Ljava/lang/String;)V";
            let from = exif(env, &source)?;
            let path = env.new_string(path)?;
            let signature = "(Ljava/lang/String;)V";
            let to = env.new_object("android/media/ExifInterface", signature, &[(&path).into()])?;
            let read = |env: &mut JNIEnv, tag: &str| -> Java<Option<String>> {
                env.with_local_frame(8, |env| {
                    let tag = env.new_string(tag)?;
                    let value = env.call_method(&from, "getAttribute", READ, &[(&tag).into()])?;
                    let value = value.l()?;
                    if value.is_null() {
                        return Ok(None);
                    }
                    Ok(Some(String::from(env.get_string(&value.into())?)))
                })
            };
            let write = |env: &mut JNIEnv, tag: &str, value: &str| -> Java<()> {
                env.with_local_frame(8, |env| {
                    let [tag, value] = [env.new_string(tag)?, env.new_string(value)?];
                    let arguments = [(&tag).into(), (&value).into()];
                    env.call_method(&to, "setAttribute", WRITE, &arguments)?;
                    Ok(())
                })
            };
            for tag in capture::TAGS {
                if let Some(value) = read(env, tag)? {
                    write(env, tag, &value)?;
                }
            }
            const DATE: &str = "DateTimeOriginal";
            const ZONE: &str = "OffsetTimeOriginal";
            if read(env, ZONE)?.is_none() {
                let recorded = match read(env, DATE)? {
                    Some(recorded) => recorded,
                    None => {
                        let date = capture::date(time, offset(env, time)?);
                        write(env, DATE, &date)?;
                        date
                    }
                };
                if let Some(zone) = capture::zone(&recorded, time) {
                    write(env, ZONE, &zone)?;
                }
            }
            env.call_method(&to, "saveAttributes", "()V", &[])?;
            Ok(())
        })?;
        // Android's own class does not know the lens.
        let lens = self
            .exif_block(&source)?
            .map_or(Vec::new(), |block| capture::lens(&block));
        if !lens.is_empty() {
            let failed = |error: std::io::Error| format!("Could not keep the lens: {error}");
            let bytes = std::fs::read(jpeg).map_err(failed)?;
            if let Some(bytes) = capture::with_lens(&bytes, &lens) {
                std::fs::write(jpeg, bytes).map_err(failed)?;
            }
        }
        Ok(())
    }

    /// The whole EXIF data of a photo, from its TIFF header on.
    fn exif_block(&self, file: &File) -> Result<Option<Vec<u8>>> {
        const LIMIT: u64 = 4 << 20;
        let mut start = Vec::new();
        let mut reader = file;
        let read = reader
            .seek(SeekFrom::Start(0))
            .and_then(|_| reader.take(256 << 10).read_to_end(&mut start));
        read.map_err(|error| format!("Could not read the photo: {error}"))?;
        if start.starts_with(&[0xff, 0xd8]) {
            return Ok(capture::exif(&start).map(|range| start[range].to_vec()));
        }
        // Where Android finds it in a HEIF photo.
        let place = self.call("find the details of the photo", |env, _| {
            const OFFSET: i32 = 33;
            const LENGTH: i32 = 34;
            let class = "android/os/ParcelFileDescriptor";
            let signature = "(I)Landroid/os/ParcelFileDescriptor;";
            let arguments = [file.as_raw_fd().into()];
            let owner = env
                .call_static_method(class, "fromFd", signature, &arguments)?
                .l()?;
            let descriptor = object(env, &owner, "getFileDescriptor", "java/io/FileDescriptor")?;
            let class = "android/media/MediaMetadataRetriever";
            let reader = env.new_object(class, "()V", &[])?;
            let signature = "(Ljava/io/FileDescriptor;)V";
            env.call_method(&reader, "setDataSource", signature, &[(&descriptor).into()])?;
            let mut number = |key: i32| -> Java<Option<u64>> {
                let signature = "(I)Ljava/lang/String;";
                let text = env.call_method(&reader, "extractMetadata", signature, &[key.into()])?;
                let text = text.l()?;
                if text.is_null() {
                    return Ok(None);
                }
                Ok(String::from(env.get_string(&text.into())?).parse().ok())
            };
            let place = number(OFFSET)?.zip(number(LENGTH)?);
            env.call_method(&reader, "release", "()V", &[])?;
            env.call_method(&owner, "close", "()V", &[])?;
            Ok(place)
        })?;
        let Some((offset, length)) = place else {
            return Ok(None);
        };
        let mut block = Vec::new();
        let read = reader
            .seek(SeekFrom::Start(offset))
            .and_then(|_| reader.take(length.min(LIMIT)).read_to_end(&mut block));
        read.map_err(|error| format!("Could not read the photo: {error}"))?;
        // Some names come before the header.
        let header = block.windows(4).take(32).position(capture::is_tiff);
        Ok(header.map(|at| block.split_off(at)))
    }

    /// Overwrites a photo, and puts the original back if that fails. `backup` holds it meanwhile.
    pub fn replace(&self, id: i64, jpeg: &Path, backup: &Path) -> Result<()> {
        const RENAME: &str = "rename the original photo";
        let uri = uri(id);
        let (name, mime, _) = self.row(id)?;
        let mut original = self.original(id)?;
        let saved = File::create(backup).and_then(|mut file| {
            std::io::copy(&mut original, &mut file)?;
            file.sync_all()
        });
        if let Err(error) = saved {
            let _ = std::fs::remove_file(backup);
            return Err(format!("Could not back up the original photo: {error}"));
        }
        // A HEIF photo becomes a JPEG, so its extension has to follow.
        let renamed = mime != "image/jpeg";
        let rename = |name: &str, mime: &str| {
            let texts = [("_display_name", name), ("mime_type", mime)];
            self.update(&uri, &texts, None, RENAME)
        };
        let write = |file: &Path| write(self.descriptor(&uri, "wt")?, file);
        if renamed {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            if let Err(error) = rename(&format!("{stem}.jpg"), "image/jpeg") {
                let _ = std::fs::remove_file(backup);
                return Err(error);
            }
        }
        let result = write(jpeg).map_err(|error| {
            let restored = write(backup).and_then(|()| match renamed {
                true => rename(&name, &mime),
                false => Ok(()),
            });
            match restored {
                Ok(()) => (error, false),
                Err(second) => (
                    format!("{error}. The original is kept inside the app: {second}"),
                    true,
                ),
            }
        });
        // It stays only if the original could not be put back, as it is the last good copy then.
        if !matches!(result, Err((_, true))) {
            let _ = std::fs::remove_file(backup);
        }
        result.map_err(|(error, _)| error)
    }

    pub fn haptic(&self, haptic: Haptic) -> Result<()> {
        // Constants of HapticFeedbackConstants.
        let kind = match haptic {
            Haptic::Hold => 0,
            Haptic::End => 1,
            Haptic::Confirm => 16,
            Haptic::Firm => 26,
            Haptic::Tick => 27,
        };
        self.call("vibrate", |env, activity| {
            let window = object(env, activity, "getWindow", "android/view/Window")?;
            let view = object(env, &window, "getDecorView", "android/view/View")?;
            env.call_method(view, "performHapticFeedback", "(I)Z", &[kind.into()])?;
            Ok(())
        })
    }

    /// Opens the system's question whether to delete photos. The app resumes after the answer.
    pub fn ask_to_delete(&self, ids: &[i64]) -> Result<()> {
        self.ask(ids, "createDeleteRequest", "ask to delete the photo")
    }

    /// The same for writing over a photo, after which [Self::writable] knows the answer.
    pub fn ask_to_write(&self, id: i64) -> Result<()> {
        self.ask(&[id], "createWriteRequest", "ask to replace the photo")
    }

    fn ask(&self, ids: &[i64], request: &str, what: &str) -> Result<()> {
        self.call(what, |env, activity| {
            let resolver = resolver(env, activity)?;
            let list = uris(env, ids)?;
            let request = env
                .call_static_method(
                    "android/provider/MediaStore",
                    request,
                    "(Landroid/content/ContentResolver;Ljava/util/Collection;)\
                     Landroid/app/PendingIntent;",
                    &[(&resolver).into(), (&list).into()],
                )?
                .l()?;
            let class = "android/content/IntentSender";
            let sender = object(env, &request, "getIntentSender", class)?;
            let none = JObject::null();
            env.call_method(
                activity,
                "startIntentSenderForResult",
                "(Landroid/content/IntentSender;ILandroid/content/Intent;III)V",
                &[
                    (&sender).into(),
                    2.into(),
                    (&none).into(),
                    0.into(),
                    0.into(),
                    0.into(),
                ],
            )?;
            Ok(())
        })
    }

    /// Opens the share sheet for photos, which the chosen app may then read.
    pub fn share(&self, ids: &[i64]) -> Result<()> {
        let Some(&first) = ids.first() else {
            return Ok(());
        };
        let one = ids.len() == 1;
        self.call("share the photos", |env, activity| {
            const GRANT_READ: i32 = 1;
            const INTENT: &str = "android/content/Intent";
            let uri = parse_uri(env, &uri(first))?;
            let none = JObject::null();
            let action = if one { "SEND" } else { "SEND_MULTIPLE" };
            let action = env.new_string(format!("android.intent.action.{action}"))?;
            let intent = env.new_object(INTENT, "(Ljava/lang/String;)V", &[(&action).into()])?;
            let mut mime = env.new_string("image/*")?;
            if one {
                let resolver = resolver(env, activity)?;
                let signature = "(Landroid/net/Uri;)Ljava/lang/String;";
                let known = env.call_method(resolver, "getType", signature, &[(&uri).into()])?;
                let known = known.l()?;
                if !known.is_null() {
                    mime = known.into();
                }
            }
            let signature = "(Ljava/lang/String;)Landroid/content/Intent;";
            env.call_method(&intent, "setType", signature, &[(&mime).into()])?;
            let extra = env.new_string("android.intent.extra.STREAM")?;
            let list = uris(env, ids)?;
            let (put, kind, value) = if one {
                ("putExtra", "Landroid/os/Parcelable;", &uri)
            } else {
                (
                    "putParcelableArrayListExtra",
                    "Ljava/util/ArrayList;",
                    &list,
                )
            };
            let signature = format!("(Ljava/lang/String;{kind})Landroid/content/Intent;");
            let arguments = [(&extra).into(), value.into()];
            env.call_method(&intent, put, signature, &arguments)?;
            let clip = env
                .call_static_method(
                    "android/content/ClipData",
                    "newRawUri",
                    "(Ljava/lang/CharSequence;Landroid/net/Uri;)Landroid/content/ClipData;",
                    &[(&none).into(), (&uri).into()],
                )?
                .l()?;
            for index in 1..ids.len() as i32 {
                env.with_local_frame(8, |env| -> Java<()> {
                    let signature = "(I)Ljava/lang/Object;";
                    let uri = env
                        .call_method(&list, "get", signature, &[index.into()])?
                        .l()?;
                    let class = "android/content/ClipData$Item";
                    let item = env.new_object(class, "(Landroid/net/Uri;)V", &[(&uri).into()])?;
                    let signature = "(Landroid/content/ClipData$Item;)V";
                    env.call_method(&clip, "addItem", signature, &[(&item).into()])?;
                    Ok(())
                })?;
            }
            let signature = "(Landroid/content/ClipData;)V";
            env.call_method(&intent, "setClipData", signature, &[(&clip).into()])?;
            let signature = "(I)Landroid/content/Intent;";
            env.call_method(&intent, "addFlags", signature, &[GRANT_READ.into()])?;
            let chooser = env
                .call_static_method(
                    INTENT,
                    "createChooser",
                    "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;",
                    &[(&intent).into(), JValue::Object(&none)],
                )?
                .l()?;
            let signature = "(Landroid/content/Intent;)V";
            env.call_method(activity, "startActivity", signature, &[(&chooser).into()])?;
            Ok(())
        })
    }
}
