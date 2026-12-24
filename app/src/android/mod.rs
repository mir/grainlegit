//! The app on Android: this thread has the window and touches, and `gpu` has a thread of its own.
//!
//! `app` holds everything between the two, and gives slow work to further threads, which answer
//! with [News].

mod app;
mod decoder;
mod erase;
mod frames;
mod gpu;
mod media;
mod models;
mod ort;

use crate::gallery::Access;
use crate::retouch::Store;
use crate::saved::Saved;
use crate::scene::Scene;
use crate::ui::{Notice, Osor, Request, Touch};
use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent, WindowManagerFlags};
use app::{App, LOOK_EVERY, News, SAVE_DELAY, Warmth};
use decoder::identity;
use erase::Eraser;
use frames::{Frames, seconds};
use gpu::{Message, Renderer, reader};
use grainlegit_renderer::interrupt;
use media::Android;
use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

pub use media::png;

/// How often to ask for the insets until Android knows them.
const RETRY: Duration = Duration::from_millis(8);

#[link(name = "log")]
unsafe extern "C" {
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

pub fn log(message: &str) {
    const INFO: c_int = 4;
    if let Ok(text) = CString::new(message) {
        unsafe { __android_log_write(INFO, c"GrainlegitRust".as_ptr(), text.as_ptr()) };
    }
}

/// A property of the system, which `adb shell setprop` sets.
fn property(name: &CStr) -> Option<String> {
    // PROP_VALUE_MAX of <sys/system_properties.h>.
    let mut value = [0u8; 92];
    let length = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
    let value = value.get(..usize::try_from(length).ok()?)?;
    (!value.is_empty()).then(|| String::from_utf8_lossy(value).into_owned())
}

type Job = Box<dyn FnOnce() + Send>;

/// A thread that does one job after another.
fn worker(name: &str) -> Sender<Job> {
    let (sender, receiver) = channel::<Job>();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || receiver.iter().for_each(|job| job()))
        .expect("a thread");
    sender
}

fn density(app: &AndroidApp) -> f32 {
    app.config().density().unwrap_or(160) as f32 / 160.0
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    std::panic::set_hook(Box::new(|panic| log(&panic.to_string())));
    let android = match Android::new(&app) {
        Ok(android) => android,
        Err(error) => return log(&error),
    };
    let folder = app.internal_data_path().unwrap_or_default();
    let mut saved = Saved::open(folder.join("recent-edits.json"));
    // The version in Kotlin had the same app id and the same patches.
    if let Err(error) = saved.import(&folder.join("../shared_prefs/last-edit.xml")) {
        log(&error);
    }
    let store = Arc::new(Store::new(folder.join("retouch")));
    // Patches that no edit needs any more.
    if let Some(retouches) = saved.retouches() {
        store.retain(retouches.iter());
    }
    let (sender, receiver) = channel();
    let decoder = worker("decoder");
    let (news, newsstand) = channel();
    let waker = app.create_waker();
    let tell: Arc<dyn Fn(News) + Send + Sync> = Arc::new(move |item| {
        let _ = news.send(item);
        waker.wake();
    });
    let eraser = {
        let tell = tell.clone();
        let tell = Arc::new(move |answer| tell(News::Models(answer)));
        let read = Arc::new(reader(sender.clone()));
        Eraser::new(&app, &android, store.clone(), worker, tell, read)
    };
    let eraser = match eraser {
        Ok(eraser) => eraser,
        Err(error) => return log(&error),
    };
    let gpu = {
        let (decoder, sender, tell) = (decoder.clone(), sender.clone(), tell.clone());
        let compiled = folder.join("compiled-shaders");
        let run = move || Renderer::new(decoder, sender, tell, store, compiled).run(&receiver);
        std::thread::Builder::new().name("gpu".into()).spawn(run)
    }
    .expect("GPU thread");
    let mut state = App::new(
        android.clone(),
        folder,
        saved,
        tell,
        sender.clone(),
        decoder,
        eraser,
    );
    // For tests: photo.jpg in the app's folder opens without the gallery.
    let test = app.external_data_path().map(|path| path.join("photo.jpg"));
    if let Some(path) = test.filter(|path| path.exists()) {
        state.open(identity(&path), move || {
            File::open(&path).map_err(|error| error.to_string())
        });
    } else if android.access() == Ok(Access::None)
        && let Err(error) = android.ask_for_access()
    {
        log(&error);
    }

    let mut frames = Frames::new();
    let mut shown: Option<Scene> = None;
    let mut open = true;
    let mut resumed = false;
    let mut kept_awake = false;
    // Whether the insets are still unknown.
    let mut unmeasured = false;
    // The last touch that the scene knows of.
    let mut touched = 0.0;
    while open {
        let changed = state.session.as_ref().and_then(|session| session.changed);
        let wait = if unmeasured {
            Some(RETRY)
        } else {
            let save = changed.map(|at| SAVE_DELAY.saturating_sub(at.elapsed()));
            // Android tells only Java code about changes, so this looks now and then.
            let looks = resumed && state.ui.browsing();
            let look = looks.then(|| LOOK_EVERY.saturating_sub(state.looked.elapsed()));
            let now = Instant::now();
            let warm = match state.models {
                Warmth::Due(at) => Some(at.saturating_duration_since(now)),
                Warmth::Cold | Warmth::Warm => None,
            };
            save.into_iter().chain(look).chain(warm).min()
        };
        if resumed && state.ui.browsing() && state.looked.elapsed() >= LOOK_EVERY {
            state.look();
        }
        let mut resized = unmeasured;
        let mut leaving = false;
        app.poll_events(wait, |event| {
            let PollEvent::Main(event) = event else {
                return;
            };
            match event {
                MainEvent::InitWindow { .. } => {
                    if let Some(window) = app.native_window() {
                        let _ = sender.send(Message::Window(window));
                        shown = None;
                        resized = true;
                    }
                }
                MainEvent::TerminateWindow { .. } => {
                    let (done, wait) = channel();
                    if sender.send(Message::NoWindow(done)).is_ok() {
                        interrupt(true);
                        let _ = wait.recv();
                    }
                }
                MainEvent::WindowResized { .. }
                | MainEvent::ContentRectChanged { .. }
                | MainEvent::ConfigChanged { .. } => resized = true,
                // Photos and permissions may have changed meanwhile.
                MainEvent::Resume { .. } => {
                    resumed = true;
                    state.resumed();
                }
                MainEvent::Pause => {
                    resumed = false;
                    leaving = true;
                }
                MainEvent::LowMemory if state.erasing.is_none() => state.eraser.save_memory(),
                // Other apps need the 4.3 GiB more than one that nobody sees.
                MainEvent::Stop => state.eraser.release(),
                MainEvent::Destroy => {
                    leaving = true;
                    open = false;
                }
                _ => {}
            }
        });
        for item in newsstand.try_iter() {
            // The same scene looks different once its photo is there.
            if matches!(item, News::Opened(..) | News::Decoded(..)) {
                shown = None;
            }
            state.hear(item);
        }
        state.save_edit(leaving);
        let Some(window) = app.native_window() else {
            continue;
        };
        if resized {
            let size = [window.width(), window.height()].map(|v| v.max(1) as u32);
            let covered = android.insets().unwrap_or_else(|error| {
                log(&error);
                Some([0.0; 2])
            });
            unmeasured = covered.is_none();
            let covered = covered.unwrap_or_default();
            state.ui.resize(size, density(&app), covered);
        }
        let mut back = false;
        let mut moved = false;
        if let Ok(mut events) = app.input_events_iter() {
            while events.next(|event| match event {
                InputEvent::MotionEvent(motion) => {
                    let changed = motion.pointer_index();
                    let kind = match motion.action() {
                        MotionAction::Down | MotionAction::PointerDown => Touch::Down,
                        MotionAction::Move => {
                            moved = true;
                            Touch::Move
                        }
                        MotionAction::Up | MotionAction::PointerUp => Touch::Up,
                        MotionAction::Cancel => Touch::Cancel,
                        _ => return InputStatus::Unhandled,
                    };
                    let time = seconds(motion.event_time());
                    touched = time;
                    for (index, pointer) in motion.pointers().enumerate() {
                        // A move or cancel is about every finger, the rest about one.
                        if matches!(kind, Touch::Move | Touch::Cancel) || index == changed {
                            let at = [pointer.x(), pointer.y()];
                            state.ui.touch(kind, pointer.pointer_id(), at, time);
                            // The next touch may be on something that this one opened.
                            if kind == Touch::Up {
                                state.ui.scene();
                            }
                        }
                    }
                    InputStatus::Handled
                }
                InputEvent::KeyEvent(key) if key.key_code() == Keycode::Back => {
                    back |= key.action() == KeyAction::Up;
                    InputStatus::Handled
                }
                _ => InputStatus::Unhandled,
            }) {}
        }
        if back
            && !state.ui.back()
            && let Err(error) = android.leave()
        {
            log(&error);
        }
        let frame = frames.take(moved);
        if let Some(time) = frame {
            // This may finish a swipe, which is a request too.
            state.ui.tick(time);
        }
        for request in state.ui.take_requests() {
            if matches!(request, Request::Turn(_)) {
                shown = None;
            }
            if let Err(error) = state.act(request) {
                log(&error);
                state.ui.set_notice(Some(Notice::Failed(error)));
            }
        }
        if state.ui.browsing() && state.session.is_some() {
            state.close();
        }
        state.prepare_erase();
        for haptic in state.ui.take_haptics() {
            if let Err(error) = android.haptic(haptic) {
                log(&error);
            }
        }
        // Now, as the next event may be long after the last touch.
        state.save_edit(false);
        // A download stops when the phone sleeps.
        let awake = matches!(state.ui.osor, Osor::Loading(_));
        if awake != kept_awake {
            kept_awake = awake;
            let flag = WindowManagerFlags::KEEP_SCREEN_ON;
            let none = WindowManagerFlags::empty();
            let [add, remove] = if awake { [flag, none] } else { [none, flag] };
            app.set_window_flags(add, remove);
        }
        // Whatever happened shows in the next frame. While a finger is down this asks at once: after
        // its next move it would be too late for the frame that follows.
        if frame.is_none() || state.ui.animating() || state.ui.touched() {
            frames.request();
        }
        if frame.is_none() {
            continue;
        }
        let scene = state.ui.scene();
        state.fill_gallery();
        if shown.as_ref() != Some(&scene) {
            let develops = !shown
                .as_ref()
                .is_some_and(|last| last.develops_like(&scene));
            shown = Some(scene.clone());
            let _ = sender.send(Message::Scene(scene, touched));
            if develops {
                // After sending, so that a render that this stops finds the new scene.
                interrupt(true);
            }
        }
    }
    let (done, wait) = channel();
    if sender.send(Message::NoWindow(done)).is_ok() {
        interrupt(true);
        let _ = wait.recv();
    }
    let _ = sender.send(Message::Quit);
    let _ = gpu.join();
}
