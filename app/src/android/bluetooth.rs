//! Talks to a camera over Bluetooth, which tells the password of its Wi-Fi and starts it.
//!
//! Android reports to the one Java class of the app, `Radio`, which passes everything on to [tell].

use super::log;
use super::media::{Android, Java, object};
use grainlegit_camera::bluetooth::{Greeting, SERVICE, START_WIFI, Wifi, characteristic as is};
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, NativeMethod};
use std::cell::{Cell, RefCell};
use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

const ADAPTER: &str = "android/bluetooth/BluetoothAdapter";
const CHARACTERISTIC: &str = "android/bluetooth/BluetoothGattCharacteristic";
/// What every characteristic has to switch its news on.
const NEWS: &str = "00002902-0000-1000-8000-00805f9b34fb";

const TRIES: usize = 3;

const UNKNOWN: &str = "The camera does not know this phone. Start pairing in its network menu: \
                       Connect to smart device, Pairing (Bluetooth)";

const SEEN: i32 = 0;
const CONNECTED: i32 = 1;
const SERVICES: i32 = 2;
const WROTE: i32 = 3;
const LISTENING: i32 = 4;
const NEWS_OF: i32 = 5;
const READ: i32 = 6;
const FOUND: i32 = 7;

struct Event {
    kind: i32,
    status: i32,
    id: String,
    data: Vec<u8>,
    device: Option<GlobalRef>,
}

/// Where events go at the moment.
static EVENTS: Mutex<Option<Sender<Event>>> = Mutex::new(None);

/// `Radio.tell`, on threads of Android.
extern "system" fn tell(
    mut env: JNIEnv,
    _: JClass,
    kind: jint,
    status: jint,
    id: JString,
    data: JByteArray,
    device: JObject,
) {
    let Ok(events) = EVENTS.lock() else {
        return;
    };
    let Some(events) = events.as_ref() else {
        return;
    };
    let id = match id.is_null() {
        true => String::new(),
        false => env.get_string(&id).map(String::from).unwrap_or_default(),
    };
    let data = match data.is_null() {
        true => Vec::new(),
        false => env.convert_byte_array(&data).unwrap_or_default(),
    };
    // Many devices are around, and only one is of interest.
    if kind == SEEN && !is_camera(&data) {
        return;
    }
    let device = (!device.is_null()).then(|| env.new_global_ref(&device).ok());
    let _ = events.send(Event {
        kind,
        status,
        id,
        data,
        device: device.flatten(),
    });
}

/// Whether what a device announces has the service of the camera, whose bytes come in reverse.
fn is_camera(data: &[u8]) -> bool {
    let digits: Vec<u8> = SERVICE.bytes().filter(|byte| *byte != b'-').collect();
    let pairs = digits.chunks_exact(2).rev();
    let id: Vec<u8> = pairs
        .filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect();
    data.windows(id.len()).any(|part| part == id)
}

fn name(of: u16) -> String {
    SERVICE.replacen("de00", &format!("{of:04x}"), 1)
}

fn uuid<'a>(env: &mut JNIEnv<'a>, text: &str) -> Java<JObject<'a>> {
    let text = env.new_string(text)?;
    let signature = "(Ljava/lang/String;)Ljava/util/UUID;";
    env.call_static_method("java/util/UUID", "fromString", signature, &[(&text).into()])?
        .l()
}

/// Android's Bluetooth, if the phone has it.
fn adapter<'a>(env: &mut JNIEnv<'a>, activity: &JObject) -> Java<JObject<'a>> {
    let service = env.new_string("bluetooth")?;
    let signature = "(Ljava/lang/String;)Ljava/lang/Object;";
    let manager = env
        .call_method(
            activity,
            "getSystemService",
            signature,
            &[(&service).into()],
        )?
        .l()?;
    object(env, &manager, "getAdapter", ADAPTER)
}

/// A class of the app. Threads of Rust know only the classes of the system.
fn class<'a>(env: &mut JNIEnv<'a>, activity: &JObject, name: &str) -> Java<JClass<'a>> {
    let loader = object(env, activity, "getClassLoader", "java/lang/ClassLoader")?;
    let name = env.new_string(name)?;
    let signature = "(Ljava/lang/String;)Ljava/lang/Class;";
    let class = env.call_method(loader, "loadClass", signature, &[(&name).into()])?;
    Ok(class.l()?.into())
}

fn text(env: &mut JNIEnv, of: &JObject, method: &str) -> Java<String> {
    let text: JString = object(env, of, method, "java/lang/String")?.into();
    match text.is_null() {
        true => Ok(String::new()),
        false => Ok(env.get_string(&text)?.into()),
    }
}

/// The address of a device with this name that the phone is paired with.
fn bonded(android: &Android, name: &str) -> Result<Option<String>> {
    android.call("list paired devices", |env, activity| {
        let adapter = adapter(env, activity)?;
        let devices = object(env, &adapter, "getBondedDevices", "java/util/Set")?;
        let devices = env.call_method(devices, "toArray", "()[Ljava/lang/Object;", &[])?;
        let devices: JObjectArray = devices.l()?.into();
        for index in 0..env.get_array_length(&devices)? {
            let device = env.get_object_array_element(&devices, index)?;
            if text(env, &device, "getName")? == name {
                return Ok(Some(text(env, &device, "getAddress")?));
            }
        }
        Ok(None)
    })
}

/// Pairs over classic Bluetooth, which ends the pairing menu of the camera. Android and the camera
/// show a code.
fn bond(android: &Android, name: &str) -> Result<String> {
    let radio = Radio::new(android)?;
    let receiver = android.call("look for classic Bluetooth", |env, activity| {
        const EXPORTED: i32 = 2;
        let class = class(env, activity, "dev.grainlegit.Radio$Found")?;
        let receiver = env.new_object(class, "()V", &[])?;
        let filter = env.new_object("android/content/IntentFilter", "()V", &[])?;
        for action in ["FOUND", "NAME_CHANGED"] {
            let action = env.new_string(format!("android.bluetooth.device.action.{action}"))?;
            let arguments = [(&action).into()];
            env.call_method(&filter, "addAction", "(Ljava/lang/String;)V", &arguments)?;
        }
        let signature = "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;I)\
                         Landroid/content/Intent;";
        let arguments = [(&receiver).into(), (&filter).into(), EXPORTED.into()];
        env.call_method(activity, "registerReceiver", signature, &arguments)?;
        let adapter = adapter(env, activity)?;
        env.call_method(adapter, "startDiscovery", "()Z", &[])?;
        env.new_global_ref(receiver)
    })?;
    let end = Instant::now() + Duration::from_secs(25);
    let mut found = None;
    while found.is_none() && Instant::now() < end {
        let left = end.saturating_duration_since(Instant::now()).as_secs();
        let Ok(event) = radio.wait(FOUND, None, left) else {
            break;
        };
        let Some(device) = event.device else {
            continue;
        };
        let its = android.call("read a name", |env, _| text(env, &device, "getName"));
        if its.is_ok_and(|its| its == name) {
            found = Some(device);
        }
    }
    android.call("end the search", |env, activity| {
        let adapter = adapter(env, activity)?;
        env.call_method(adapter, "cancelDiscovery", "()Z", &[])?;
        let signature = "(Landroid/content/BroadcastReceiver;)V";
        let receiver = [(&receiver).into()];
        env.call_method(activity, "unregisterReceiver", signature, &receiver)?;
        Ok(())
    })?;
    let device = found.ok_or("The camera is not ready to pair")?;
    log("Bluetooth: pairing, which needs a code");
    let started = android.call("pair", |env, _| {
        env.call_method(&device, "createBond", "()Z", &[])?.z()
    })?;
    if !started {
        return Err("Android could not start pairing".into());
    }
    let end = Instant::now() + Duration::from_secs(60);
    let mut begun = false;
    while Instant::now() < end {
        const NONE: i32 = 10;
        const PAIRED: i32 = 12;
        let state = android.call("check pairing", |env, _| {
            env.call_method(&device, "getBondState", "()I", &[])?.i()
        })?;
        match state {
            PAIRED => {
                log("Bluetooth: paired");
                return android.call("read an address", |env, _| text(env, &device, "getAddress"));
            }
            NONE if begun => return Err("The phone and the camera did not pair".into()),
            NONE => {}
            _ => begun = true,
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("Nobody confirmed the code".into())
}

/// Whether the phone's Bluetooth is on.
pub fn enabled(android: &Android) -> bool {
    let enabled = android.call("check Bluetooth", |env, activity| {
        let adapter = adapter(env, activity)?;
        env.call_method(&adapter, "isEnabled", "()Z", &[])?.z()
    });
    enabled.unwrap_or(false)
}

/// A connection to a camera, which ends when this is dropped.
pub struct Radio {
    android: Android,
    radio: GlobalRef,
    gatt: Option<GlobalRef>,
    events: Receiver<Event>,
    /// What came before anything waited for it: an answer can be faster than the news that the
    /// question was sent.
    early: RefCell<Vec<Event>>,
    /// Whether there is a connection.
    up: Cell<bool>,
}

impl Drop for Radio {
    fn drop(&mut self) {
        // Closing at once leaves the connection up for another second, and the camera waits for its
        // end.
        let gatt = self.gatt.take();
        let end = |method: &str| {
            let _ = self.android.call("end Bluetooth", |env, _| {
                if let Some(gatt) = &gatt {
                    env.call_method(gatt, method, "()V", &[])?;
                }
                Ok(())
            });
        };
        end("disconnect");
        if self.up.get() {
            let start = Instant::now();
            // Nothing else comes of this kind but the end.
            let _ = self.wait_for(CONNECTED, None, Duration::from_millis(1500));
            log(&format!(
                "Bluetooth: free after {} ms",
                start.elapsed().as_millis()
            ));
        }
        end("close");
        if let Ok(mut events) = EVENTS.lock() {
            *events = None;
        }
    }
}

impl Radio {
    fn new(android: &Android) -> Result<Self> {
        let radio = android.call("prepare Bluetooth", |env, activity| {
            let class = class(env, activity, "dev.grainlegit.Radio")?;
            let method = NativeMethod {
                name: "tell".into(),
                sig: "(IILjava/lang/String;[BLandroid/bluetooth/BluetoothDevice;)V".into(),
                fn_ptr: tell as *mut _,
            };
            env.register_native_methods(&class, &[method])?;
            let radio = env.new_object(&class, "()V", &[])?;
            env.new_global_ref(radio)
        })?;
        let (sender, events) = channel();
        *EVENTS.lock().map_err(|error| error.to_string())? = Some(sender);
        Ok(Self {
            android: android.clone(),
            radio,
            gatt: None,
            events,
            early: RefCell::new(Vec::new()),
            up: Cell::new(false),
        })
    }

    /// The next event of this kind, and of this characteristic.
    fn wait(&self, kind: i32, of: Option<u16>, seconds: u64) -> Result<Event> {
        self.wait_for(kind, of, Duration::from_secs(seconds))
    }

    fn wait_for(&self, kind: i32, of: Option<u16>, patience: Duration) -> Result<Event> {
        let end = Instant::now() + patience;
        let of = of.map(name).unwrap_or_default();
        loop {
            let mut early = self.early.borrow_mut();
            let known = early
                .iter()
                .position(|event| event.kind == kind && event.id == of);
            let left = end.saturating_duration_since(Instant::now());
            let event = match known {
                Some(index) => early.remove(index),
                None => self.events.recv_timeout(left).map_err(|_| {
                    format!("The camera does not answer over Bluetooth at step {kind}")
                })?,
            };
            if event.kind == CONNECTED {
                self.up.set(event.status == 0);
            }
            if event.kind == CONNECTED && event.status != 0 {
                return Err(format!("The camera ended Bluetooth ({})", event.status));
            }
            if event.kind == kind && event.id == of {
                return match event.status {
                    status if status != 0 && kind != SEEN => {
                        Err(format!("Bluetooth failed at step {kind} with {status}"))
                    }
                    _ => Ok(event),
                };
            }
            if event.kind != SEEN {
                early.push(event);
            }
        }
    }

    /// Looks for a camera, until `stop`.
    fn find(&self, patience: Duration, stop: &dyn Fn() -> bool) -> Result<Option<GlobalRef>> {
        let scan = |start: bool| {
            self.android.call("look for Bluetooth", |env, activity| {
                let adapter = adapter(env, activity)?;
                let callback = [(&self.radio).into()];
                let class = "(Landroid/bluetooth/BluetoothAdapter$LeScanCallback;)";
                if start {
                    let signature = format!("{class}Z");
                    return env
                        .call_method(adapter, "startLeScan", signature, &callback)?
                        .z();
                }
                env.call_method(adapter, "stopLeScan", format!("{class}V"), &callback)?;
                Ok(true)
            })
        };
        if !scan(true)? {
            return Err("Android does not look for Bluetooth devices now".into());
        }
        let end = Instant::now() + patience;
        let found = loop {
            let found = self.wait_for(SEEN, None, Duration::from_millis(100));
            if found.is_ok() || Instant::now() > end || stop() {
                break found;
            }
        };
        let _ = scan(false);
        let Ok(found) = found else {
            return Ok(None);
        };
        log(&format!(
            "Bluetooth: found the camera at {} dBm",
            found.status
        ));
        Ok(found.device)
    }

    fn connect(&mut self, device: &GlobalRef) -> Result<()> {
        let radio = &self.radio;
        let gatt = self.android.call("connect over Bluetooth", |env, activity| {
            const LOW_ENERGY: i32 = 2;
            let signature = "(Landroid/content/Context;ZLandroid/bluetooth/BluetoothGattCallback;I)\
                             Landroid/bluetooth/BluetoothGatt;";
            let arguments = [
                activity.into(),
                JValue::Bool(0),
                radio.into(),
                LOW_ENERGY.into(),
            ];
            let gatt = env.call_method(device, "connectGatt", signature, &arguments)?;
            env.new_global_ref(gatt.l()?)
        })?;
        self.gatt = Some(gatt);
        self.wait(CONNECTED, None, 15)?;
        self.on_gatt("discover services", |env, gatt| {
            // Many short questions follow, so the radios had better talk often.
            const HIGH: i32 = 1;
            env.call_method(gatt, "requestConnectionPriority", "(I)Z", &[HIGH.into()])?;
            env.call_method(gatt, "discoverServices", "()Z", &[])?.z()
        })?;
        self.wait(SERVICES, None, 15)?;
        Ok(())
    }

    /// Starts something with the connection, which Android may not take.
    fn on_gatt(
        &self,
        what: &str,
        act: impl FnOnce(&mut JNIEnv, &GlobalRef) -> Java<bool>,
    ) -> Result<()> {
        let gatt = self.gatt.as_ref().ok_or("No Bluetooth connection")?;
        match self.android.call(what, |env, _| act(env, gatt))? {
            true => Ok(()),
            false => Err(format!("Android could not {what} over Bluetooth")),
        }
    }

    fn listen(&self, to: u16, confirmed: bool) -> Result<()> {
        self.on_gatt("listen", |env, gatt| {
            let it = characteristic(env, gatt, to)?;
            let signature = format!("(L{CHARACTERISTIC};Z)Z");
            let arguments = [(&it).into(), true.into()];
            env.call_method(gatt, "setCharacteristicNotification", signature, &arguments)?;
            let id = uuid(env, NEWS)?;
            let signature = "(Ljava/util/UUID;)Landroid/bluetooth/BluetoothGattDescriptor;";
            let switch = env.call_method(&it, "getDescriptor", signature, &[(&id).into()])?;
            let switch = switch.l()?;
            let value = env.byte_array_from_slice(&[if confirmed { 2 } else { 1 }, 0])?;
            let signature = "(Landroid/bluetooth/BluetoothGattDescriptor;[B)I";
            let arguments = [(&switch).into(), (&value).into()];
            Ok(env
                .call_method(gatt, "writeDescriptor", signature, &arguments)?
                .i()?
                == 0)
        })?;
        // Somebody may have to confirm a code first.
        self.wait(LISTENING, Some(to), 45).map(drop)
    }

    fn write(&self, to: u16, data: &[u8]) -> Result<()> {
        self.on_gatt("write", |env, gatt| {
            const ANSWERED: i32 = 2;
            let it = characteristic(env, gatt, to)?;
            let data = env.byte_array_from_slice(data)?;
            let signature = format!("(L{CHARACTERISTIC};[BI)I");
            let arguments = [(&it).into(), (&data).into(), ANSWERED.into()];
            Ok(env
                .call_method(gatt, "writeCharacteristic", signature, &arguments)?
                .i()?
                == 0)
        })?;
        self.wait(WROTE, Some(to), 20).map(drop)
    }

    fn read(&self, from: u16) -> Result<Vec<u8>> {
        self.on_gatt("read", |env, gatt| {
            let it = characteristic(env, gatt, from)?;
            let signature = format!("(L{CHARACTERISTIC};)Z");
            env.call_method(gatt, "readCharacteristic", signature, &[(&it).into()])?
                .z()
        })?;
        Ok(self.wait(READ, Some(from), 20)?.data)
    }
}

fn characteristic<'a>(env: &mut JNIEnv<'a>, gatt: &GlobalRef, of: u16) -> Java<JObject<'a>> {
    let id = uuid(env, SERVICE)?;
    let signature = "(Ljava/util/UUID;)Landroid/bluetooth/BluetoothGattService;";
    let service = env
        .call_method(gatt, "getService", signature, &[(&id).into()])?
        .l()?;
    let id = uuid(env, &name(of))?;
    let signature = format!("(Ljava/util/UUID;)L{CHARACTERISTIC};");
    env.call_method(service, "getCharacteristic", signature, &[(&id).into()])?
        .l()
}

fn random() -> Result<[u8; 8]> {
    let mut bytes = [0; 8];
    let mut file = std::fs::File::open("/dev/urandom").map_err(|error| error.to_string())?;
    file.read_exact(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Gives this phone the same ids after the app is installed again, so that a camera still knows it.
/// Ids from before stay.
pub fn keep_ids(android: &Android, folder: &Path) -> Result<()> {
    let (wide, short) = (folder.join(crate::import::IDENTITY), folder.join(IDENTITY));
    if wide.exists() && short.exists() {
        return Ok(());
    }
    // Android makes this one for each phone and each key that signs apps.
    let id = android.call("read the id of the phone", |env, activity| {
        let resolver = object(
            env,
            activity,
            "getContentResolver",
            "android/content/ContentResolver",
        )?;
        let name = env.new_string("android_id")?;
        let signature = "(Landroid/content/ContentResolver;Ljava/lang/String;)Ljava/lang/String;";
        let arguments = [(&resolver).into(), (&name).into()];
        let class = "android/provider/Settings$Secure";
        let id = env.call_static_method(class, "getString", signature, &arguments)?;
        let id: JString = id.l()?.into();
        match id.is_null() {
            true => Ok(String::new()),
            false => Ok(env.get_string(&id)?.into()),
        }
    })?;
    let id = u64::from_str_radix(&id, 16).map_err(|error| error.to_string())?;
    let [first, second, third] = crate::import::ids(id);
    let save = |path: &Path, id: &[u8]| match path.exists() {
        true => Ok(()),
        false => std::fs::write(path, id).map_err(|error| error.to_string()),
    };
    save(&wide, &[first, second].concat())?;
    let mut third = third;
    third[0] = KIND;
    save(&short, &third)
}

const IDENTITY: &str = "camera-bluetooth";

/// What the ids of phones start with.
const KIND: u8 = 1;

/// The id that cameras know this phone by. Made once.
fn identity(folder: &Path) -> Result<[u8; 8]> {
    let path = folder.join(IDENTITY);
    if let Ok(Ok(id)) = std::fs::read(&path).map(<[u8; 8]>::try_from)
        && id[0] == KIND
    {
        return Ok(id);
    }
    let mut id = random()?;
    id[0] = KIND;
    std::fs::write(path, id).map_err(|error| error.to_string())?;
    Ok(id)
}

enum Asked {
    /// There is no camera.
    Nobody,
    /// The camera knows the app, but is not paired with the phone. It has this name.
    Unpaired(String),
    Ready(Ready),
}

/// A camera that waits for one more word to start its Wi-Fi. Dropping this ends the connection.
pub struct Ready {
    radio: Radio,
    wifi: Wifi,
    doubt: Option<Doubt>,
}

/// The phone is paired with this camera, but not by this app. It may be that the camera has
/// forgotten what the phone still remembers. Then it does not start its Wi-Fi.
pub struct Doubt {
    camera: String,
    address: String,
}

impl Doubt {
    /// The Wi-Fi did start.
    pub fn settle(self, folder: &Path) {
        if let Err(error) = std::fs::write(folder.join(PAIRED), self.address) {
            log(&format!("Could not remember the pairing: {error}"));
        }
    }

    /// What to do if it did not.
    pub fn advice(&self) -> String {
        format!(
            "In Android's Bluetooth settings, forget {}, then start pairing on the camera",
            self.camera
        )
    }
}

impl Ready {
    /// Has the camera start its Wi-Fi, which it does once Bluetooth is free.
    pub fn start(self, folder: &Path) -> Result<(Wifi, Option<Doubt>)> {
        self.radio.write(is::CONNECT, &START_WIFI)?;
        log("Bluetooth: asked for Wi-Fi");
        drop(self.radio);
        let lines = format!("{}\n{}", self.wifi.name, self.wifi.password);
        if let Err(error) = std::fs::write(folder.join(TOLD), lines) {
            log(&format!("Could not remember the Wi-Fi: {error}"));
        }
        std::thread::sleep(START);
        Ok((self.wifi, self.doubt))
    }
}

/// How it goes, for whoever waits.
pub enum Step {
    Found,
    /// Somebody has to compare a code.
    Pairing,
}

/// Greets a camera nearby, after pairing with it if needed and if `pair`. None if there is no
/// camera, and once `stop`.
///
/// Cameras tend to hang up on the first connection, so this tries again.
pub fn greet(
    android: &Android,
    folder: &Path,
    patience: Duration,
    pair: bool,
    tell: &dyn Fn(Step),
    stop: &dyn Fn() -> bool,
) -> Result<Option<Ready>> {
    let mut failed = 0;
    loop {
        match ask(android, folder, patience, tell, stop) {
            _ if stop() => return Ok(None),
            Ok(Asked::Nobody) => return Ok(None),
            Ok(Asked::Ready(ready)) => return Ok(Some(ready)),
            Ok(Asked::Unpaired(_)) if !pair => return Ok(None),
            Ok(Asked::Unpaired(name)) => {
                tell(Step::Pairing);
                let address = bond(android, &name)?;
                std::fs::write(folder.join(PAIRED), address).map_err(|error| error.to_string())?;
                // The camera leaves its menu first.
                std::thread::sleep(Duration::from_secs(3));
            }
            Err(error) => {
                failed += 1;
                if failed >= TRIES {
                    return Err(error);
                }
                log(&format!("Bluetooth: {error}"));
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

/// A greeting in the background, before anybody asks for the camera.
pub struct Ahead {
    since: Instant,
    stop: Arc<AtomicBool>,
    found: Arc<AtomicBool>,
    thread: JoinHandle<Result<Option<Ready>>>,
}

/// How long to look for a camera ahead.
const AHEAD: Duration = Duration::from_secs(20);

impl Ahead {
    /// None if this app never paired the phone with a camera.
    pub fn start(android: &Android, folder: &Path) -> Option<Self> {
        if !folder.join(PAIRED).exists() {
            return None;
        }
        let (stop, found) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        let (android, folder) = (android.clone(), folder.to_owned());
        let (stopped, seen) = (Arc::clone(&stop), Arc::clone(&found));
        let run = move || {
            let tell = |_| seen.store(true, Ordering::Relaxed);
            let stop = || stopped.load(Ordering::Relaxed);
            greet(&android, &folder, AHEAD, false, &tell, &stop)
        };
        let thread = std::thread::Builder::new().name("camera ahead".into());
        let thread = thread.spawn(run).ok()?;
        Some(Self {
            since: Instant::now(),
            stop,
            found,
            thread,
        })
    }

    /// Ends this without waiting. Returns it if it takes a moment.
    pub fn cancel(self) -> Option<Self> {
        self.stop.store(true, Ordering::Relaxed);
        // This drops the camera if there is one. Otherwise the thread does.
        (!self.thread.is_finished()).then_some(self)
    }

    /// Whether this was cancelled, and has ended since.
    pub fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed) && self.thread.is_finished()
    }

    /// Whether this looked for as long without finding a camera.
    pub fn in_vain(&self, patience: Duration) -> bool {
        !self.found.load(Ordering::Relaxed) && self.since.elapsed() >= patience
    }

    /// The camera, if this finds one in this time since it started. Only one thread at a time can
    /// use Bluetooth, so this waits for the end of the other.
    pub fn finish(
        self,
        patience: Duration,
        tell: &dyn Fn(Step),
        stop: &dyn Fn() -> bool,
    ) -> Option<Ready> {
        let mut told = false;
        while !self.thread.is_finished() {
            let found = self.found.load(Ordering::Relaxed);
            if found && !told {
                tell(Step::Found);
                told = true;
            }
            if stop() || !found && self.since.elapsed() > patience {
                self.stop.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        match self.thread.join() {
            Ok(Ok(ready)) => ready,
            Ok(Err(error)) => {
                log(&format!("Bluetooth: ahead, {error}"));
                None
            }
            Err(_) => None,
        }
    }
}

/// The Wi-Fi that a camera last told. Nobody but the app can read it.
const TOLD: &str = "camera-wifi";
/// How long a camera takes to start its Wi-Fi, mostly less. Android looks for it at once in a fifth
/// of a second. If it is not there yet, Android looks everywhere, which takes 5 seconds.
const START: Duration = Duration::from_millis(1800);
/// How long that Wi-Fi may still be on.
const FRESH: Duration = Duration::from_secs(600);

/// The Wi-Fi that a camera was asked to start a moment ago.
pub fn told(folder: &Path) -> Option<Wifi> {
    let path = folder.join(TOLD);
    let changed = |path| std::fs::metadata(path).ok()?.modified().ok();
    let at: std::time::SystemTime = changed(path.clone())?;
    if changed(folder.join(crate::import::PLACE)).is_some_and(|place| place > at) {
        return None;
    }
    let age = at.elapsed();
    if age.ok()? > FRESH {
        return None;
    }
    let lines = std::fs::read_to_string(path).ok()?;
    let (name, password) = lines.split_once('\n')?;
    Some(Wifi {
        name: name.into(),
        password: password.into(),
    })
}

/// Remembers the address of the camera that this app paired the phone with.
pub const PAIRED: &str = "camera-paired";

fn ask(
    android: &Android,
    folder: &Path,
    patience: Duration,
    tell: &dyn Fn(Step),
    stop: &dyn Fn() -> bool,
) -> Result<Asked> {
    let start = Instant::now();
    let step = |what: &str| {
        log(&format!(
            "Bluetooth: {what} after {} ms",
            start.elapsed().as_millis()
        ))
    };
    let mut radio = Radio::new(android)?;
    let Some(device) = radio.find(patience, stop)? else {
        return Ok(Asked::Nobody);
    };
    tell(Step::Found);
    radio.connect(&device)?;
    step("connected");
    for (to, confirmed) in [
        (0x2008, false),
        (0x200A, false),
        (0x2020, true),
        (0x2021, true),
        (is::GREETING, true),
    ] {
        radio.listen(to, confirmed)?;
    }
    step("listening");
    let failed = |error: grainlegit_camera::Error| error.to_string();
    let greeting = Greeting::new(identity(folder)?, random()?);
    // The camera hangs up here if it does not know the app, unless somebody started pairing there.
    let unknown = |error: String| match radio.up.get() {
        true => error,
        false => UNKNOWN.into(),
    };
    radio
        .write(is::GREETING, &greeting.first())
        .map_err(unknown)?;
    let answer = radio.wait(NEWS_OF, Some(is::GREETING), 10);
    let answer = answer.map_err(unknown)?.data;
    let (second, greeted) = greeting.second(&answer).map_err(failed)?;
    radio.write(is::GREETING, &second)?;
    let answer = radio.wait(NEWS_OF, Some(is::GREETING), 10)?.data;
    let session = greeted.accept(&answer).map_err(failed)?;
    step("accepted");
    let mut name = b"Grainlegit".to_vec();
    name.resize(32, 0);
    radio.write(is::NAME, &name)?;
    let camera = radio.read(is::CAMERA)?;
    let camera = String::from_utf8_lossy(&camera);
    let camera = camera.trim_matches(['\0', ' ']);
    let control = radio.read(is::CONTROL)?;
    log(&format!("Bluetooth: control {control:02x?}"));
    if let [first, second] = control[..]
        && second & 15 == 1
    {
        radio.write(is::CONTROL, &[first, second & 0xF0])?;
    }
    let ours = std::fs::read_to_string(folder.join(PAIRED)).ok();
    let doubt = match bonded(android, camera)? {
        Some(address) if ours == Some(address.clone()) => None,
        Some(address) => Some(Doubt {
            camera: camera.into(),
            address,
        }),
        None => return Ok(Asked::Unpaired(camera.into())),
    };
    let wifi = session.wifi(&radio.read(is::WIFI)?).map_err(failed)?;
    step("ready");
    Ok(Asked::Ready(Ready { radio, wifi, doubt }))
}
