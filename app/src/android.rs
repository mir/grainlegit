//! The Android app: touches on this thread, and the GPU on another.

use crate::colour::Profile;
use crate::edit::{Edit, Tool};
use crate::engine::{Engine, Grain};
use crate::erase::{Answer, Eraser, View};
use crate::export::{Buffered, CANCELLED, Job as Export, baked_grain};
use crate::gallery::{Access, Shot, Tab, Wanted};
use crate::geometry::{Geometry, Layout};
use crate::media::{self, Android};
use crate::painter::PAGES;
use crate::photo::{self, Detail, DetailKey, Gain, Photo, Source};
use crate::removal::{Baked, Read, Reader};
use crate::retouch::{Retouch, Store};
use crate::saved::Saved;
use crate::scene::Scene;
use crate::state::{Brush, Sample, Work};
use crate::ui::{Notice, Osor, Page, Request, Touch, Ui};
use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::ndk::native_window::NativeWindow;
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent, WindowManagerFlags};
use grainlegit_renderer::Edit as Native;
use grainlegit_renderer::embed::{self, interrupt};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::collections::{HashMap, VecDeque};
use std::ffi::{CString, c_char, c_int, c_void};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long a slider rests before the exact grain replaces the approximate one.
const REFINE_DELAY: Duration = Duration::from_millis(120);
/// How often to look for new photos.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long a photo shows before models open for it.
const WARM_DELAY: Duration = Duration::from_millis(500);
/// How long an edit rests before it is saved.
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// How often animations move.
const FRAME: Duration = Duration::from_millis(8);

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

pub fn log(message: &str) {
    const INFO: c_int = 4;
    if let Ok(text) = CString::new(message) {
        unsafe { __android_log_write(INFO, c"GrainlegitRust".as_ptr(), text.as_ptr()) };
    }
}

enum Message {
    Window(NativeWindow),
    /// The window goes away once this is answered.
    NoWindow(Sender<()>),
    Photo(Photo),
    Scene(Scene),
    Detail(DetailKey, Result<Detail, String>),
    /// A layer of the gallery and its picture.
    Picture(u32, Vec<u8>),
    /// Starts an export of the open photo.
    Export(Native, Geometry, Vec<Retouch>, Sender<Result<(), String>>),
    /// Resamples pixels for a model.
    Read(Read, Sender<Result<Vec<u8>, String>>),
    /// Renders this part of the export.
    Tile([u32; 4], Detail, Sender<Result<Vec<u8>, String>>),
    EndExport,
    /// Renders a photo to show beside the open one.
    Page(PageJob),
    Quit,
}

struct PageJob {
    serial: u64,
    layer: u32,
    photo: Photo,
    edit: Native,
    geometry: Geometry,
    retouches: Vec<Retouch>,
}

/// What other threads found out for the interface.
enum News {
    /// The photo of the session with this number.
    Opened(u64, Result<Photo, String>),
    Sampled([u32; 2], Result<Sample, String>),
    Library(Access, Result<(Vec<Shot>, i64), String>),
    /// Where the photos of a day were taken.
    Place(i64, Option<String>),
    Picture(Wanted, Vec<u8>),
    Progress(f32),
    /// Whether it replaced a photo, and the photo.
    Exported(bool, Result<i64, String>),
    /// A neighbour of the open photo.
    Decoded(i64, Result<Photo, String>),
    /// The page with this number is ready.
    Page(u64),
    /// Saved edits whose photos do not open any more.
    Lost(Vec<i64>),
    Models(Answer),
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

/// The pictures that the gallery waits for.
#[derive(Default)]
struct Pictures {
    wanted: Mutex<Vec<Wanted>>,
    added: Condvar,
}

impl Pictures {
    fn add(&self, pictures: Vec<Wanted>) {
        let mut wanted = self.wanted.lock().expect("the pictures");
        for picture in pictures {
            // The layer now belongs to this one.
            wanted.retain(|old| old.layer != picture.layer);
            wanted.push(picture);
        }
        self.added.notify_all();
    }

    /// Waits for the latest one, which is the likeliest to be on the screen still.
    fn next(&self) -> Wanted {
        let mut wanted = self.wanted.lock().expect("the pictures");
        loop {
            match wanted.pop() {
                Some(picture) => return picture,
                None => wanted = self.added.wait(wanted).expect("the pictures"),
            }
        }
    }
}

/// The photo in the editor.
struct Session {
    number: u64,
    uri: String,
    seed: u64,
    stored: Edit,
    changed: Option<Instant>,
    source: Option<Arc<dyn Source>>,
}

/// A photo beside the open one, ready to swipe to.
struct Neighbour {
    id: i64,
    seed: u64,
    edit: Edit,
    serial: u64,
    layer: u32,
    frame: [u32; 2],
    ready: bool,
}

/// Everything on the main thread except for the window.
struct App {
    android: Android,
    folder: PathBuf,
    ui: Ui,
    saved: Saved,
    session: Option<Session>,
    sessions: u64,
    /// The photos that a swipe moves through, and whether they are the edited ones.
    album: Vec<i64>,
    edited: bool,
    /// 1 after swiping forward, -1 after swiping back.
    heading: i32,
    /// The open photo and its neighbours. None for one that cannot be read.
    decoded: HashMap<i64, Option<Photo>>,
    /// The neighbour that is being read.
    decoding: Option<i64>,
    neighbours: Vec<Neighbour>,
    serial: u64,
    /// Seeds of photos without a saved edit, so that a neighbour has the grain it will open with.
    seeds: HashMap<i64, u64>,
    /// The photos that the system asks about.
    deleting: Vec<i64>,
    replacing: Option<i64>,
    /// Set to stop the export that runs.
    export: Option<Arc<AtomicBool>>,
    tell: Arc<dyn Fn(News) + Send + Sync>,
    renderer: Sender<Message>,
    decoder: Sender<Job>,
    ahead: Sender<Job>,
    library: Sender<Job>,
    places: Sender<Job>,
    /// The state of the library at the last look, and when that was.
    generation: Arc<AtomicI64>,
    looked: Instant,
    pictures: Arc<Pictures>,
    eraser: Eraser,
    /// The number of the erase session that the models know of.
    erasing: Option<u64>,
    /// The last view that they looked at, by the number of the photo's session, and its number.
    looked_at: Option<(u64, Geometry, Vec<Retouch>)>,
    looks: u64,
    /// When to open the first models. None once they are.
    warm_at: Option<Instant>,
    warm: bool,
}

/// Has the GPU thread resample pixels.
fn reader(renderer: Sender<Message>) -> impl Fn(Read) -> Result<Vec<u8>, String> + Send + Sync {
    let renderer = Mutex::new(renderer);
    move |read| {
        const GONE: &str = "The renderer stopped";
        let (reply, answer) = channel();
        let renderer = renderer.lock().map_err(|_| GONE)?;
        renderer
            .send(Message::Read(read, reply))
            .map_err(|_| GONE)?;
        drop(renderer);
        answer.recv().map_err(|_| GONE)?
    }
}

impl App {
    /// The open photo as the models should see it.
    fn view(&self) -> Option<View> {
        let edit = self.ui.state.preview();
        Some(View {
            source: self.session.as_ref()?.source.clone()?,
            geometry: edit.geometry,
            retouches: edit.retouches,
        })
    }

    /// Keeps the models at work on what the Erase tool shows.
    fn prepare_erase(&mut self) {
        let number = self.ui.state.erase.as_ref().map(|erase| erase.number);
        if self.erasing != number {
            if self.erasing.is_some() {
                self.eraser.end();
            }
            self.erasing = number;
            if number.is_some() {
                self.eraser.begin();
            }
        }
        let Some(erase) = &self.ui.state.erase else {
            self.ui.preparing = false;
            if self.warm_at.is_some_and(|at| at <= Instant::now()) {
                self.warm_at = None;
                self.warm = true;
                self.eraser.warm_up();
            }
            return;
        };
        // The photo is about to change once more while a removal runs.
        let settled = !matches!(erase.work, Some(Work::Removing | Work::Refining));
        if !self.ui.can_find || erase.brush != Brush::Tap || !settled {
            return;
        }
        let Some(session) = self.session.as_ref().filter(|s| s.source.is_some()) else {
            return;
        };
        let session = session.number;
        let (geometry, retouches) = (self.ui.state.edit.geometry, &erase.draft);
        let same = self
            .looked_at
            .as_ref()
            .is_some_and(|last| last.0 == session && last.1 == geometry && last.2 == *retouches);
        if !same && let Some(view) = self.view() {
            self.looked_at = Some((session, geometry, view.retouches.clone()));
            self.looks += 1;
            self.ui.preparing = true;
            self.eraser.look(self.looks, view);
        }
    }

    fn learn(&mut self, answer: Answer) {
        match answer {
            Answer::Looked(number, result) => {
                if number != self.looks {
                    return;
                }
                self.ui.preparing = false;
                if let Err(error) = result {
                    log(&format!("Selection: {error}"));
                    self.ui.can_find = false;
                    self.looked_at = None;
                    if let Some(erase) = &mut self.ui.state.erase {
                        erase.brush = Brush::Add;
                    }
                }
            }
            Answer::Found(number, result) => {
                if let Err(error) = &result {
                    log(&format!("Selection: {error}"));
                }
                self.ui.found(number, result);
            }
            Answer::Filled(number, result, better) => self.ui.filled(number, result, better),
            Answer::Refined(number, result) => {
                if let Err(error) = &result {
                    log(&format!("OSOR: {error}"));
                }
                self.ui.refined(number, result);
            }
            Answer::Downloading(share) => self.ui.osor = Osor::Loading(share),
            Answer::Downloaded(result) => {
                let error = self.eraser.downloaded(result);
                self.ui.osor = if self.eraser.lacks_osor() {
                    Osor::Missing(error)
                } else {
                    Osor::Settled
                };
                if self.erasing.is_some() {
                    self.eraser.begin();
                }
            }
        }
    }

    /// Finds the saved edits whose photos are gone, though the app may see every photo.
    fn check_edited(&self, photos: &[Shot]) {
        let missing: Vec<i64> = self
            .saved
            .uris()
            .filter_map(media::id)
            .filter(|id| !photos.iter().any(|photo| photo.id == *id))
            .collect();
        if missing.is_empty() {
            return;
        }
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let _ = self.library.send(Box::new(move || {
            let lost = missing.into_iter().filter(|id| android.open(*id).is_err());
            tell(News::Lost(lost.collect()));
        }));
    }

    /// Reads the list of photos again if another app changed it.
    fn look(&mut self) {
        self.looked = Instant::now();
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let last = self.generation.clone();
        let _ = self.library.send(Box::new(move || {
            let Ok(now) = android.generation() else {
                return;
            };
            if last.swap(now, Ordering::Relaxed) != now {
                let access = android.access().unwrap_or_default();
                tell(News::Library(access, android.photos()));
            }
        }));
    }

    /// Reads the list of photos again.
    fn refresh(&self) {
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let last = self.generation.clone();
        let _ = self.library.send(Box::new(move || {
            if let Ok(now) = android.generation() {
                last.store(now, Ordering::Relaxed);
            }
            let access = android.access().unwrap_or_default();
            tell(News::Library(access, android.photos()));
        }));
    }

    fn show_edited(&mut self) {
        let edited = self.saved.uris().filter_map(media::id).collect();
        self.ui.gallery.set_edited(edited);
    }

    /// The seed and edit of a photo in the library.
    fn entry(&mut self, id: i64) -> (u64, Edit) {
        self.saved.find(&media::uri(id)).unwrap_or_else(|| {
            let seed = *self.seeds.entry(id).or_insert_with(new_seed);
            (seed, Edit::default())
        })
    }

    fn begin(&mut self, uri: String, seed: u64, edit: Edit) -> u64 {
        self.sessions += 1;
        self.session = Some(Session {
            number: self.sessions,
            uri,
            seed,
            stored: edit,
            changed: None,
            source: None,
        });
        self.sessions
    }

    /// Opens a file outside the library.
    fn open(&mut self, uri: String, open: impl Fn() -> Result<File, String> + Send + 'static) {
        self.close();
        let (seed, edit) = self
            .saved
            .find(&uri)
            .unwrap_or_else(|| (new_seed(), Edit::default()));
        self.ui.edit(edit.clone(), false);
        let number = self.begin(uri, seed, edit);
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let _ = self.decoder.send(Box::new(move || {
            tell(News::Opened(number, load(&android, open, seed)));
        }));
    }

    /// Opens a photo of the library, from the gallery or by a swipe.
    fn show(&mut self, id: i64, swiped: bool) {
        self.save_edit(true);
        log(&format!("Photo {id} opens"));
        let (seed, edit) = self.entry(id);
        if swiped {
            self.ui.turn(edit.clone(), true);
        } else {
            self.ui.edit(edit.clone(), true);
        }
        let number = self.begin(media::uri(id), seed, edit);
        match self.decoded.get(&id) {
            Some(Some(photo)) if photo.seed == seed => {
                let photo = photo.clone();
                self.opened(photo);
            }
            // It arrives soon.
            _ if self.decoding == Some(id) => {}
            _ => {
                let (android, tell) = (self.android.clone(), self.tell.clone());
                let _ = self.decoder.send(Box::new(move || {
                    let photo = load(&android, || android.open(id), seed);
                    tell(News::Opened(number, photo));
                }));
            }
        }
        self.arrange();
    }

    /// Shows the photo of the session.
    fn opened(&mut self, photo: Photo) {
        let Some(session) = &mut self.session else {
            return;
        };
        self.ui.open(photo.source.size());
        if !self.warm {
            self.warm_at = Some(Instant::now() + WARM_DELAY);
        }
        session.source = Some(photo.source.clone());
        if let Some(id) = media::id(&session.uri) {
            self.decoded.insert(id, Some(photo.clone()));
        }
        let _ = self.renderer.send(Message::Photo(photo));
        self.arrange();
    }

    fn neighbour(&self, step: i32) -> Option<i64> {
        let id = media::id(&self.session.as_ref()?.uri)?;
        let place = self.album.iter().position(|other| *other == id)?;
        let place = place.checked_add_signed(step as isize)?;
        self.album.get(place).copied()
    }

    /// Prepares the photos that a swipe would show: two onward and one back.
    fn arrange(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        let (open, ready) = (media::id(&session.uri), session.source.is_some());
        let steps = [self.heading, -self.heading, 2 * self.heading];
        let wanted: Vec<i64> = steps
            .into_iter()
            .filter_map(|step| self.neighbour(step))
            .collect();
        self.neighbours.retain(|page| wanted.contains(&page.id));
        self.decoded
            .retain(|id, _| wanted.contains(id) || open == Some(*id));
        for &id in &wanted {
            let (seed, edit) = self.entry(id);
            let photo = match self.decoded.get(&id) {
                Some(Some(photo)) if photo.seed == seed => photo.clone(),
                Some(None) => continue,
                _ if ready && self.decoding.is_none() => {
                    self.decoding = Some(id);
                    let (android, tell) = (self.android.clone(), self.tell.clone());
                    let _ = self.ahead.send(Box::new(move || {
                        let photo = load(&android, || android.open(id), seed);
                        tell(News::Decoded(id, photo));
                    }));
                    continue;
                }
                _ => continue,
            };
            let same = |page: &Neighbour| page.id == id && page.seed == seed && page.edit == edit;
            if self.neighbours.iter().any(same) {
                continue;
            }
            self.neighbours.retain(|page| page.id != id);
            let free = |layer: &u32| self.neighbours.iter().all(|page| page.layer != *layer);
            let Some(layer) = (0..PAGES).find(free) else {
                continue;
            };
            self.serial += 1;
            self.neighbours.push(Neighbour {
                id,
                seed,
                serial: self.serial,
                layer,
                frame: Layout::new(photo.source.size(), &edit.geometry).output,
                ready: false,
                edit: edit.clone(),
            });
            let _ = self.renderer.send(Message::Page(PageJob {
                serial: self.serial,
                layer,
                photo,
                edit: edit.native(),
                geometry: edit.geometry,
                retouches: edit.retouches.clone(),
            }));
        }
        self.ui.beside = [-1, 1].map(|step| {
            let id = self.neighbour(step)?;
            let page = self.neighbours.iter().find(|page| page.id == id);
            Some(Page {
                layer: page.filter(|page| page.ready).map(|page| page.layer),
                frame: page.map_or([1; 2], |page| page.frame),
            })
        });
    }

    /// Saves the edit once it rests, or at once.
    fn save_edit(&mut self, now: bool) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !self.ui.browsing() && session.stored != self.ui.state.edit {
            session.stored = self.ui.state.edit.clone();
            session.changed = Some(Instant::now());
        }
        if session
            .changed
            .is_some_and(|at| now || at.elapsed() >= SAVE_DELAY)
        {
            session.changed = None;
            let stored = self
                .saved
                .store(&session.uri, "Photo", session.seed, &session.stored);
            if let Err(error) = stored {
                log(&error);
            }
        }
    }

    fn close(&mut self) {
        self.save_edit(true);
        self.session = None;
        self.decoded.clear();
        self.neighbours.clear();
        self.show_edited();
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Opened(number, photo) => {
                let session = self.session.as_ref();
                if session.is_none_or(|session| session.number != number) {
                    return;
                }
                match photo {
                    Ok(photo) => self.opened(photo),
                    Err(error) => self.ui.show_message(Some(error)),
                }
            }
            News::Decoded(id, photo) => {
                self.decoding = None;
                let waits = self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.source.is_none() && media::id(&s.uri) == Some(id));
                match photo {
                    Ok(photo) if waits => return self.opened(photo),
                    Err(error) if waits => self.ui.show_message(Some(error)),
                    Ok(photo) => {
                        self.decoded.insert(id, Some(photo));
                    }
                    Err(error) => {
                        log(&error);
                        self.decoded.insert(id, None);
                    }
                }
                self.arrange();
            }
            News::Page(serial) => {
                for page in &mut self.neighbours {
                    page.ready |= page.serial == serial;
                }
                self.arrange();
            }
            News::Sampled(at, sample) => self.ui.set_sample(at, sample),
            News::Library(access, Ok((photos, today))) => {
                let mut gone = std::mem::take(&mut self.deleting);
                gone.retain(|id| !photos.iter().any(|photo| photo.id == *id));
                if !gone.is_empty() {
                    self.ui.gallery.stop_picking();
                }
                for id in gone {
                    self.forget(id);
                }
                log(&format!("{} photos with {access:?} access", photos.len()));
                if access == Access::Full {
                    self.check_edited(&photos);
                }
                self.ui.gallery.set_photos(access, photos, today);
                if !self.edited {
                    self.album = self.ui.gallery.ids(Tab::Photos);
                    self.arrange();
                }
            }
            News::Library(_, Err(error)) => log(&error),
            News::Lost(ids) => {
                for id in ids {
                    self.forget(id);
                }
            }
            News::Models(answer) => self.learn(answer),
            News::Place(day, place) => self.ui.gallery.set_place(day, place),
            News::Picture(picture, rgba) => {
                if self.ui.gallery.loaded(picture) {
                    let _ = self.renderer.send(Message::Picture(picture.layer, rgba));
                }
            }
            News::Progress(share) => self.ui.set_notice(Some(Notice::Saving(share))),
            News::Exported(replaced, result) => {
                self.export = None;
                if let (true, Ok(id)) = (replaced, &result) {
                    self.replaced(*id);
                }
                self.ui.set_notice(match result {
                    Ok(id) if replaced => Some(Notice::Replaced(id)),
                    Ok(id) => Some(Notice::Saved(id)),
                    Err(error) if error == CANCELLED => None,
                    Err(error) => {
                        log(&error);
                        Some(Notice::Failed(error))
                    }
                });
                self.refresh();
            }
        }
    }

    /// Starts over from a photo that now contains its edit.
    fn replaced(&mut self, id: i64) {
        let uri = media::uri(id);
        self.ui.gallery.forget(id);
        self.decoded.remove(&id);
        self.neighbours.retain(|page| page.id != id);
        self.seeds.remove(&id);
        // Its grain is in the pixels already.
        let edit = Edit::default().with(Tool::Grain, 0.0);
        let seed = new_seed();
        if let Err(error) = self.saved.store(&uri, "Photo", seed, &edit) {
            log(&error);
        }
        self.show_edited();
        if !self.session.as_ref().is_some_and(|s| s.uri == uri) {
            return self.arrange();
        }
        self.ui.edit(edit.clone(), true);
        let number = self.begin(uri, seed, edit);
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let _ = self.decoder.send(Box::new(move || {
            let photo = load(&android, || android.open(id), seed);
            tell(News::Opened(number, photo));
        }));
    }

    /// Drops a deleted photo.
    fn forget(&mut self, id: i64) {
        let uri = media::uri(id);
        let open = self.session.as_ref().is_some_and(|s| s.uri == uri);
        let next = self.neighbour(1).or_else(|| self.neighbour(-1));
        if open {
            self.session = None;
        }
        self.album.retain(|other| *other != id);
        if let Err(error) = self.saved.remove(&uri) {
            log(&error);
        }
        self.ui.gallery.forget(id);
        self.show_edited();
        match next {
            Some(next) if open => self.show(next, true),
            None if open => self.ui.browse(),
            _ => self.arrange(),
        }
    }

    /// The app came back, perhaps from a question of the system.
    fn resumed(&mut self) {
        self.refresh();
        if let Some(id) = self.replacing.take()
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.uri == media::uri(id))
            && self.android.writable(id)
        {
            self.export(Some(id));
        }
    }

    fn act(&mut self, request: Request) -> Result<(), String> {
        match request {
            Request::Sample(geometry, at) => {
                let source = self.session.as_ref().and_then(|s| s.source.clone());
                if let Some(source) = source {
                    let tell = self.tell.clone();
                    let retouches = self.ui.state.edit.retouches.clone();
                    let read = reader(self.renderer.clone());
                    let _ = self.decoder.send(Box::new(move || {
                        let read: &Reader = &read;
                        let sample =
                            photo::sample(source.as_ref(), &geometry, &retouches, at, read);
                        tell(News::Sampled(at, sample));
                    }));
                }
                Ok(())
            }
            Request::Find(at) => {
                if let Some(erase) = &self.ui.state.erase {
                    self.eraser.find(erase.number, at);
                }
                Ok(())
            }
            Request::Remove => {
                let erase = self.ui.state.erase.as_ref();
                if let (Some(erase), Some(view)) = (erase, self.view())
                    && let Some(bounds) = erase.selection.bounds
                {
                    let mask = erase.selection.mask.clone();
                    self.eraser.remove(erase.number, view, mask, bounds);
                }
                Ok(())
            }
            Request::Download => {
                self.eraser.download();
                Ok(())
            }
            Request::CancelDownload => {
                self.eraser.cancel_download();
                Ok(())
            }
            Request::Allow => self.android.ask_for_access(),
            Request::Open(id) => {
                self.edited = self.ui.gallery.tab == Tab::Edited;
                self.album = self.ui.gallery.ids(self.ui.gallery.tab);
                self.heading = 1;
                self.show(id, false);
                Ok(())
            }
            Request::Turn(step) => {
                if let Some(id) = self.neighbour(step) {
                    self.heading = step;
                    self.show(id, true);
                }
                Ok(())
            }
            Request::Save => {
                self.export(None);
                Ok(())
            }
            Request::Replace => {
                let id = self.session.as_ref().and_then(|s| media::id(&s.uri));
                if let Some(id) = id {
                    self.android.ask_to_write(id)?;
                    self.replacing = Some(id);
                }
                Ok(())
            }
            Request::CancelSave => {
                if let Some(cancelled) = &self.export {
                    cancelled.store(true, Ordering::Relaxed);
                }
                Ok(())
            }
            Request::Share(ids) => self.android.share(&ids),
            Request::Delete(ids) => {
                self.android.ask_to_delete(&ids)?;
                self.deleting = ids;
                Ok(())
            }
            Request::DeleteOpen => {
                let id = self.session.as_ref().and_then(|s| media::id(&s.uri));
                let Some(id) = id else {
                    return Ok(());
                };
                self.android.ask_to_delete(&[id])?;
                self.deleting = vec![id];
                Ok(())
            }
        }
    }

    /// Saves a new photo, or writes over one.
    fn export(&mut self, replace: Option<i64>) {
        let Some(session) = &self.session else {
            return;
        };
        let (Some(source), None) = (session.source.clone(), &self.export) else {
            return;
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        self.export = Some(cancelled.clone());
        self.ui.set_notice(Some(Notice::Saving(0.0)));
        let edit = self.ui.state.edit.clone();
        let (geometry, native, seed) = (edit.geometry, edit.native(), session.seed);
        // From here, so that it still finds this photo open.
        let (reply, ready) = channel();
        let _ = self
            .renderer
            .send(Message::Export(native, geometry, edit.retouches, reply));
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let renderer = self.renderer.clone();
        let path = self.folder.join("export.jpg");
        let backup = self.folder.join("original.backup");
        let run = move || {
            const GONE: &str = "The renderer stopped";
            let start = Instant::now();
            let mut render = |inner, detail| {
                let (reply, tile) = channel();
                let _ = renderer.send(Message::Tile(inner, detail, reply));
                tile.recv().map_err(|_| GONE.to_owned())?
            };
            let source = Buffered::new(source);
            let job = Export {
                source: &source,
                geometry,
                edit: native,
                seed,
                cancelled: &|| cancelled.load(Ordering::Relaxed),
                progress: &|share| tell(News::Progress(share)),
            };
            let result = ready
                .recv()
                .unwrap_or_else(|_| Err(GONE.into()))
                .and_then(|()| job.run(&path, &mut render))
                .and_then(|()| match replace {
                    None => android.add(&path),
                    Some(id) => {
                        android.keep_details(id, &path)?;
                        // Stopping halfway through writing would leave a broken photo.
                        if cancelled.load(Ordering::Relaxed) {
                            return Err(CANCELLED.into());
                        }
                        android.replace(id, &path, &backup).map(|()| id)
                    }
                });
            let _ = renderer.send(Message::EndExport);
            let _ = std::fs::remove_file(&path);
            log(&format!("Export took {} ms", start.elapsed().as_millis()));
            tell(News::Exported(replace.is_some(), result));
        };
        let thread = std::thread::Builder::new().name("export".into());
        thread.spawn(run).expect("a thread");
    }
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
        let run = move || Renderer::new(decoder, sender, tell, store).run(&receiver);
        std::thread::Builder::new().name("gpu".into()).spawn(run)
    }
    .expect("GPU thread");
    let pictures = Arc::new(Pictures::default());
    for _ in 0..4 {
        let (android, pictures, tell) = (android.clone(), pictures.clone(), tell.clone());
        let load = move || {
            loop {
                let wanted = pictures.next();
                match android.picture(wanted.id) {
                    Ok(rgba) => tell(News::Picture(wanted, rgba)),
                    Err(error) => log(&error),
                }
            }
        };
        let thread = std::thread::Builder::new().name("pictures".into());
        thread.spawn(load).expect("a thread");
    }
    let mut state = App {
        android: android.clone(),
        ui: Ui::default(),
        saved,
        folder,
        session: None,
        sessions: 0,
        album: Vec::new(),
        edited: false,
        heading: 1,
        decoded: HashMap::new(),
        decoding: None,
        neighbours: Vec::new(),
        serial: 0,
        seeds: HashMap::new(),
        deleting: Vec::new(),
        replacing: None,
        export: None,
        tell,
        renderer: sender.clone(),
        decoder,
        ahead: worker("ahead"),
        library: worker("library"),
        places: worker("places"),
        generation: Arc::default(),
        looked: Instant::now(),
        pictures,
        eraser,
        erasing: None,
        looked_at: None,
        looks: 0,
        warm_at: None,
        warm: false,
    };
    state.ui.can_find = state.eraser.can_find();
    state.ui.license = crate::models::LICENSE;
    if state.eraser.lacks_osor() {
        state.ui.osor = Osor::Missing(None);
    }
    state.show_edited();
    state.ui.browse();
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

    let begin = Instant::now();
    let mut shown: Option<Scene> = None;
    let mut open = true;
    let mut resumed = false;
    let mut kept_awake = false;
    // Whether the insets are still unknown.
    let mut unmeasured = false;
    while open {
        let changed = state.session.as_ref().and_then(|session| session.changed);
        let wait = if state.ui.animating() || unmeasured {
            Some(FRAME)
        } else {
            let save = changed.map(|at| SAVE_DELAY.saturating_sub(at.elapsed()));
            // Android tells only Java code about changes, so this looks now and then.
            let looks = resumed && state.ui.browsing();
            let look = looks.then(|| LOOK_EVERY.saturating_sub(state.looked.elapsed()));
            let now = Instant::now();
            let warm = state.warm_at.map(|at| at.saturating_duration_since(now));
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
        if let Ok(mut events) = app.input_events_iter() {
            while events.next(|event| match event {
                InputEvent::MotionEvent(motion) => {
                    let changed = motion.pointer_index();
                    let kind = match motion.action() {
                        MotionAction::Down | MotionAction::PointerDown => Touch::Down,
                        MotionAction::Move => Touch::Move,
                        MotionAction::Up | MotionAction::PointerUp => Touch::Up,
                        MotionAction::Cancel => Touch::Cancel,
                        _ => return InputStatus::Unhandled,
                    };
                    let time = begin.elapsed().as_secs_f64();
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
        // This may finish a swipe, which is a request too.
        state.ui.tick(begin.elapsed().as_secs_f64());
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
        let scene = state.ui.scene();
        state.pictures.add(state.ui.gallery.take_wanted());
        for (day, ids) in state.ui.gallery.take_unplaced() {
            let (android, tell) = (android.clone(), state.tell.clone());
            let _ = state.places.send(Box::new(move || {
                // Most days have no place, so this stops after a few photos.
                let place = ids
                    .iter()
                    .take(6)
                    .find_map(|id| android.location(*id).ok()?);
                let name = place.and_then(|place| match android.place(place) {
                    Ok(name) => name,
                    Err(error) => {
                        log(&error);
                        None
                    }
                });
                tell(News::Place(day, name));
            }));
        }
        if shown.as_ref() != Some(&scene) {
            let develops = !shown
                .as_ref()
                .is_some_and(|last| last.develops_like(&scene));
            shown = Some(scene.clone());
            let _ = sender.send(Message::Scene(scene));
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

struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    // Dropped after the surface that draws to it.
    _window: NativeWindow,
}

struct Renderer {
    tell: Arc<dyn Fn(News) + Send + Sync>,
    /// Whether the open photo still has to show for the first time.
    fresh: bool,
    /// Photos to render while there is nothing else to do.
    pages: VecDeque<PageJob>,
    export: Option<embed::Export>,
    decoder: Sender<Job>,
    sender: Sender<Message>,
    source: Option<Arc<dyn Source>>,
    /// The detail that the decoder is working on.
    requested: Option<DetailKey>,
    /// The detail that last failed to load.
    unavailable: Option<DetailKey>,
    store: Arc<Store>,
    screen: Option<Screen>,
    gpu: Option<(wgpu::Instance, wgpu::Adapter, Engine)>,
    photo: Option<Photo>,
    scene: Option<Scene>,
    timing: Timing,
}

impl Renderer {
    fn new(
        decoder: Sender<Job>,
        sender: Sender<Message>,
        tell: Arc<dyn Fn(News) + Send + Sync>,
        store: Arc<Store>,
    ) -> Self {
        Self {
            tell,
            fresh: false,
            pages: VecDeque::new(),
            export: None,
            decoder,
            sender,
            source: None,
            requested: None,
            unavailable: None,
            store,
            screen: None,
            gpu: None,
            photo: None,
            scene: None,
            timing: Timing::default(),
        }
    }

    fn run(mut self, receiver: &Receiver<Message>) {
        // When to replace approximate grain, if it shows.
        let mut refine: Option<Instant> = None;
        // Whether the scene may want more thumbnails.
        let mut thumbnails = false;
        loop {
            let first = match refine {
                Some(at) => receiver.recv_timeout(at.saturating_duration_since(Instant::now())),
                None if thumbnails
                    || (self.gpu.is_some() && !self.fresh && !self.pages.is_empty()) =>
                {
                    receiver.recv_timeout(Duration::ZERO)
                }
                None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let live = match first {
                Ok(message) => {
                    interrupt(false);
                    let mut next = Some(message);
                    let mut changed = false;
                    while let Some(message) = next {
                        if matches!(message, Message::Quit) {
                            return;
                        }
                        // Exports and pictures change nothing on the screen by themselves.
                        changed |= !matches!(
                            message,
                            Message::Export(..)
                                | Message::Tile(..)
                                | Message::Read(..)
                                | Message::EndExport
                                | Message::Picture(..)
                                | Message::Page(..)
                                // A scene follows it.
                                | Message::Photo(..)
                        );
                        self.take(message);
                        next = receiver.try_recv().ok();
                    }
                    let due = refine.is_some_and(|at| at <= Instant::now());
                    if !changed && !due {
                        continue;
                    }
                    changed
                }
                Err(RecvTimeoutError::Timeout) => {
                    interrupt(false);
                    if refine.is_none() {
                        if !thumbnails {
                            // Nothing on the screen changes yet.
                            self.page();
                            continue;
                        }
                        thumbnails = self.thumbnail();
                    }
                    false
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            refine = match self.draw(live) {
                Ok(Some(Grain::Live | Grain::Stopped)) => Some(Instant::now() + REFINE_DELAY),
                Ok(_) => None,
                Err(error) => {
                    log(&format!("Frame failed: {error}"));
                    None
                }
            };
            self.request_detail();
            let sheet = self
                .scene
                .as_ref()
                .is_some_and(|scene| scene.thumbnails.is_some());
            thumbnails = sheet && (live || thumbnails);
        }
    }

    /// Renders one more thumbnail, and returns whether there was one.
    fn thumbnail(&mut self) -> bool {
        let (Some((_, _, engine)), Some(scene)) = (&mut self.gpu, &self.scene) else {
            return false;
        };
        engine.thumbnail(scene).unwrap_or_else(|error| {
            log(&format!("Thumbnail failed: {error}"));
            false
        })
    }

    /// Renders the next photo to show beside the open one.
    fn page(&mut self) {
        let (Some((_, _, engine)), Some(job)) = (&mut self.gpu, self.pages.pop_front()) else {
            return;
        };
        let start = Instant::now();
        match engine.page(
            job.layer,
            &job.photo,
            &job.edit,
            &job.geometry,
            &job.retouches,
        ) {
            Ok(()) => (self.tell)(News::Page(job.serial)),
            Err(error) => log(&format!("Page failed: {error}")),
        }
        let time = start.elapsed().as_millis();
        log(&format!("Page {} in {time} ms", job.serial));
    }

    /// Has the decoder read the part of the photo that a full-size view needs.
    fn request_detail(&mut self) {
        let (Some((_, _, engine)), Some(scene), Some(source)) =
            (&self.gpu, &self.scene, &self.source)
        else {
            return;
        };
        // One at a time: the next frame after it asks again for what it needs then.
        if self.requested.is_none()
            && let Some(key) = engine.missing_detail(scene)
            && self.unavailable != Some(key)
        {
            self.requested = Some(key);
            let (source, sender) = (source.clone(), self.sender.clone());
            let _ = self.decoder.send(Box::new(move || {
                let detail = photo::load_detail(source.as_ref(), key);
                let _ = sender.send(Message::Detail(key, detail));
            }));
        }
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Window(window) => match self.open_window(window) {
                Ok(screen) => self.screen = Some(screen),
                Err(error) => log(&format!("Window failed: {error}")),
            },
            Message::NoWindow(done) => {
                self.screen = None;
                if let Some((_, _, engine)) = &self.gpu {
                    engine.raise_clock(false);
                }
                let _ = done.send(());
            }
            Message::Photo(photo) => {
                self.source = Some(photo.source.clone());
                self.photo = Some(photo);
                self.upload();
            }
            Message::Scene(scene) => self.scene = Some(scene),
            Message::Detail(key, detail) => {
                let Some((_, _, engine)) = &mut self.gpu else {
                    return;
                };
                self.requested = None;
                if let Err(error) = detail.and_then(|detail| engine.set_detail(&detail)) {
                    // Without this the same request would follow at once.
                    self.unavailable = Some(key);
                    log(&format!("Detail failed: {error}"));
                }
            }
            Message::Picture(layer, rgba) => {
                if let Some((_, _, engine)) = &mut self.gpu {
                    engine.set_picture(layer, &rgba);
                }
            }
            Message::Read(read, reply) => {
                let pixels = match &self.gpu {
                    Some((_, _, engine)) => engine.read(&read),
                    None => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(pixels);
            }
            Message::Export(edit, geometry, retouches, reply) => {
                let export = match &mut self.gpu {
                    Some((_, _, engine)) => engine.export(edit, &geometry, &retouches),
                    None => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(export.map(|export| self.export = Some(export)));
            }
            Message::Tile(inner, detail, reply) => {
                let tile = match (&self.gpu, &self.export) {
                    (Some((_, _, engine)), Some(export)) => engine.tile(export, inner, &detail),
                    _ => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(tile);
            }
            Message::EndExport => self.export = None,
            Message::Page(job) => {
                self.pages.retain(|other| other.layer != job.layer);
                self.pages.push_back(job);
            }
            Message::Quit => {}
        }
    }

    fn upload(&mut self) {
        if let (Some((_, _, engine)), Some(photo)) = (&mut self.gpu, &self.photo) {
            engine.open(photo);
            self.photo = None;
            self.fresh = true;
        }
    }

    fn open_window(&mut self, window: NativeWindow) -> Result<Screen, String> {
        // The old surface has to go before the same window gets a new one.
        self.screen = None;
        let start = Instant::now();
        let instance = match &self.gpu {
            Some((instance, _, _)) => instance.clone(),
            None => wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::VULKAN,
                flags: wgpu::InstanceFlags::empty(),
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            }),
        };
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(AndroidDisplayHandle::new().into()),
            raw_window_handle: AndroidNdkWindowHandle::new(window.ptr().cast()).into(),
        };
        // Screen keeps the window for as long as the surface.
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.map_err(|error| error.to_string())?;
        let adapter = match &self.gpu {
            Some((_, adapter, _)) => adapter.clone(),
            None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            }))
            .map_err(|error| error.to_string())?,
        };
        let size = [window.width(), window.height()].map(|v| v.max(1) as u32);
        let mut config = surface
            .get_default_config(&adapter, size[0], size[1])
            .ok_or("The GPU cannot present to this window")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|format| !format.has_srgb_suffix())
        {
            config.format = format;
        }
        if self.gpu.is_none() {
            let engine = Engine::new(&adapter, config.format, self.store.clone())?;
            log(&format!(
                "{}: {:?} {}x{}, clock control {}, ready in {} ms",
                adapter.get_info().name,
                config.format,
                size[0],
                size[1],
                engine.has_clock(),
                start.elapsed().as_millis()
            ));
            self.gpu = Some((instance, adapter, engine));
            self.upload();
        }
        let (_, _, engine) = self.gpu.as_ref().expect("opened above");
        surface.configure(engine.device(), &config);
        Ok(Screen {
            surface,
            config,
            _window: window,
        })
    }

    fn draw(&mut self, live: bool) -> Result<Option<Grain>, String> {
        let (Some(screen), Some((_, _, engine)), Some(scene)) =
            (&mut self.screen, &mut self.gpu, &self.scene)
        else {
            return Ok(None);
        };
        let [width, height] = scene.view.viewport;
        if [screen.config.width, screen.config.height] != [width, height] {
            [screen.config.width, screen.config.height] = [width, height];
            screen.surface.configure(engine.device(), &screen.config);
        }
        let start = Instant::now();
        // A photo appears with its real grain, as it did beside the last one.
        let grain = engine.develop(scene, live && !self.fresh)?;
        if grain != Grain::Stopped && scene.page.is_none() {
            self.fresh = false;
        }
        let film = start.elapsed();
        // Approximate grain means that a slider is moving; a stopped render, that it moved again.
        engine.raise_clock(grain != Grain::Exact);
        if grain != Grain::Stopped {
            use wgpu::CurrentSurfaceTexture::{Lost, Outdated, Suboptimal, Success};
            let texture = match screen.surface.get_current_texture() {
                Outdated | Lost => {
                    screen.surface.configure(engine.device(), &screen.config);
                    screen.surface.get_current_texture()
                }
                texture => texture,
            };
            let texture = match texture {
                Success(texture) | Suboptimal(texture) => texture,
                status => return Err(format!("no surface texture: {status:?}")),
            };
            engine.paint(scene, &texture.texture.create_view(&Default::default()));
            engine.queue().present(texture);
        }
        self.timing.add(grain, scene.page.is_some(), film);
        Ok(Some(grain))
    }
}

/// Logs how fast frames follow each other while a slider or the gallery moves.
#[derive(Default)]
struct Timing {
    last: Option<Instant>,
    film: Vec<f64>,
    interval: Vec<f64>,
}

impl Timing {
    fn add(&mut self, grain: Grain, page: bool, film: Duration) {
        const STILL: Duration = Duration::from_millis(100);
        let now = Instant::now();
        if self.last.is_some_and(|last| now - last > STILL) {
            self.report();
        }
        let film = film.as_secs_f64() * 1000.0;
        if grain == Grain::Live || page {
            if let Some(last) = self.last.replace(now) {
                self.interval.push((now - last).as_secs_f64() * 1000.0);
            }
            self.film.push(film);
            return;
        }
        if grain == Grain::Exact && film > 12.0 {
            log(&format!("Exact grain in {film:.1} ms"));
        }
        self.report();
    }

    fn report(&mut self) {
        self.last = None;
        if self.interval.len() >= 20 {
            let summary = |values: &mut Vec<f64>| {
                values.sort_by(f64::total_cmp);
                let at = |share: f64| values[((values.len() - 1) as f64 * share) as usize];
                format!("{:.1} ms median, {:.1} ms p95", at(0.5), at(0.95))
            };
            log(&format!(
                "{} moving frames: film {}; frame to frame {}",
                self.film.len(),
                summary(&mut self.film),
                summary(&mut self.interval)
            ));
        }
        self.film.clear();
        self.interval.clear();
    }
}

fn new_seed() -> u64 {
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    time.as_nanos() as u64
}

/// Reads a photo for the preview, with its gain map.
fn load(
    android: &Android,
    open: impl Fn() -> Result<File, String>,
    seed: u64,
) -> Result<Photo, String> {
    let start = Instant::now();
    let mut file = PhotoFile::new(open()?)?;
    file.gain = Some((android.clone(), open()?));
    let photo = Photo::load(Arc::new(file), seed)?;
    log(&format!("Decoded in {} ms", start.elapsed().as_millis()));
    Ok(photo)
}

/// Names a file, and changes when its content does.
fn identity(path: &Path) -> String {
    let changed = std::fs::metadata(path).ok().and_then(|file| {
        let time = file.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
        Some(format!("{}-{}", file.len(), time.ok()?.as_millis()))
    });
    format!("{}#{}", path.display(), changed.unwrap_or_default())
}

// Android's own decoder, from <android/imagedecoder.h>.
#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AImageDecoder_createFromFd(fd: c_int, decoder: *mut *mut c_void) -> c_int;
    fn AImageDecoder_createFromBuffer(
        bytes: *const c_void,
        length: usize,
        decoder: *mut *mut c_void,
    ) -> c_int;
    fn AImageDecoder_delete(decoder: *mut c_void);
    fn AImageDecoder_getHeaderInfo(decoder: *const c_void) -> *const c_void;
    fn AImageDecoderHeaderInfo_getWidth(info: *const c_void) -> i32;
    fn AImageDecoderHeaderInfo_getHeight(info: *const c_void) -> i32;
    fn AImageDecoderHeaderInfo_getDataSpace(info: *const c_void) -> i32;
    fn AImageDecoder_setAndroidBitmapFormat(decoder: *mut c_void, format: i32) -> c_int;
    fn AImageDecoder_setDataSpace(decoder: *mut c_void, space: i32) -> c_int;
    fn AImageDecoder_setTargetSize(decoder: *mut c_void, width: i32, height: i32) -> c_int;
    fn AImageDecoder_setCrop(decoder: *mut c_void, crop: Crop) -> c_int;
    fn AImageDecoder_decodeImage(
        decoder: *mut c_void,
        pixels: *mut c_void,
        stride: usize,
        size: usize,
    ) -> c_int;
}

/// ARect of <android/rect.h>.
#[repr(C)]
struct Crop {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// Reads from a file that has to stay open.
struct Decoder {
    decoder: *mut c_void,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { AImageDecoder_delete(self.decoder) };
    }
}

fn check(step: &str, status: c_int) -> Result<(), String> {
    match status {
        0 => Ok(()),
        status => Err(format!("Android could not {step} the photo ({status})")),
    }
}

impl Decoder {
    fn new(file: &mut File) -> Result<Self, String> {
        // Decoding moves the position.
        file.seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut decoder = std::ptr::null_mut();
        check("open", unsafe {
            AImageDecoder_createFromFd(file.as_raw_fd(), &mut decoder)
        })?;
        Ok(Self { decoder })
    }

    /// Size of the upright photo.
    fn size(&self) -> [u32; 2] {
        unsafe {
            let info = AImageDecoder_getHeaderInfo(self.decoder);
            [
                AImageDecoderHeaderInfo_getWidth(info),
                AImageDecoderHeaderInfo_getHeight(info),
            ]
        }
        .map(|v| v.max(1) as u32)
    }
}

/// Decodes a whole picture from memory, with colours multiplied by its alpha.
pub fn decode(bytes: &[u8]) -> Result<([u32; 2], Vec<u8>), String> {
    let mut raw = std::ptr::null_mut();
    check("open", unsafe {
        AImageDecoder_createFromBuffer(bytes.as_ptr().cast(), bytes.len(), &mut raw)
    })?;
    let decoder = Decoder { decoder: raw };
    let extent = decoder.size();
    let stride = extent[0] as usize * 4;
    let mut rgba = vec![0; stride * extent[1] as usize];
    unsafe {
        check(
            "convert",
            AImageDecoder_setAndroidBitmapFormat(raw, RGBA_8888),
        )?;
        check("convert", AImageDecoder_setDataSpace(raw, SRGB))?;
        let pixels = rgba.as_mut_ptr().cast();
        check(
            "decode",
            AImageDecoder_decodeImage(raw, pixels, stride, rgba.len()),
        )?;
    }
    Ok((extent, rgba))
}

/// A photo in a file, of any kind that Android decodes.
struct PhotoFile {
    file: Mutex<File>,
    size: [u32; 2],
    /// The photo's own colours, where Android does not notice them.
    profile: Option<Profile>,
    /// Another opening of the file, to read the gain map at the same time.
    gain: Option<(Android, File)>,
}

const SRGB: i32 = 142_671_872;
const RGBA_8888: i32 = 1;

impl PhotoFile {
    fn new(mut file: File) -> Result<Self, String> {
        let decoder = Decoder::new(&mut file)?;
        let size = decoder.size();
        let space = unsafe {
            AImageDecoderHeaderInfo_getDataSpace(AImageDecoder_getHeaderInfo(decoder.decoder))
        };
        drop(decoder);
        // Android converts the colours that it knows of itself.
        let profile = (space == SRGB).then(|| Profile::read(&mut file)).flatten();
        if profile.is_some() {
            log("The photo has its own colours");
        } else if space != SRGB {
            log(&format!("Android converts colours from {space:#x}"));
        }
        Ok(Self {
            file: Mutex::new(file),
            size,
            profile,
            gain: None,
        })
    }
}

impl Source for PhotoFile {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
        let mut file = self.file.lock().map_err(|error| error.to_string())?;
        let decoder = Decoder::new(&mut file)?;
        let raw = decoder.decoder;
        let [left, top, right, bottom] = region;
        // Android scales the whole photo first and crops the result.
        let part = [right - left, bottom - top];
        let scale = |v: u32, axis: usize| {
            let scaled = f64::from(v) * f64::from(extent[axis]) / f64::from(part[axis]);
            scaled.round() as i32
        };
        let [left, top] = [scale(left, 0), scale(top, 1)];
        let [width, height] = extent.map(|v| v as i32);
        let stride = extent[0] as usize * 4;
        let mut rgba = vec![0; stride * extent[1] as usize];
        unsafe {
            check(
                "convert",
                AImageDecoder_setAndroidBitmapFormat(raw, RGBA_8888),
            )?;
            check("convert", AImageDecoder_setDataSpace(raw, SRGB))?;
            if part != extent {
                let [w, h] = [scale(self.size[0], 0), scale(self.size[1], 1)];
                check("scale", AImageDecoder_setTargetSize(raw, w, h))?;
            }
            if part != self.size {
                let crop = Crop {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                };
                check("crop", AImageDecoder_setCrop(raw, crop))?;
            }
            check(
                "decode",
                AImageDecoder_decodeImage(raw, rgba.as_mut_ptr().cast(), stride, rgba.len()),
            )?;
        }
        if let Some(profile) = &self.profile {
            profile.convert(&mut rgba);
        }
        Ok(rgba)
    }

    fn baked(&self) -> Option<Baked> {
        // The description comes before the pixels.
        const HEAD: u64 = 1024 * 1024;
        let mut file = self.file.lock().ok()?;
        file.seek(SeekFrom::Start(0)).ok()?;
        let mut head = Vec::new();
        (&*file).take(HEAD).read_to_end(&mut head).ok()?;
        baked_grain(&head)
    }

    fn gain(&self) -> Option<Gain> {
        const HEAD: u64 = 512 * 1024;
        let (android, file) = self.gain.as_ref()?;
        let mut file = file;
        let start = Instant::now();
        let mut head = Vec::new();
        file.take(HEAD).read_to_end(&mut head).ok()?;
        // Decoding the photo once more takes long, so only do it for photos that say they are HDR.
        let hdr = [
            &b"hdrgm"[..],
            b"hdr-gain-map",
            b"21496",
            b"tmap",
            b"HDRGainMap",
        ]
        .iter()
        .any(|name| head.windows(name.len()).any(|part| part == *name));
        if !hdr {
            return None;
        }
        file.seek(SeekFrom::Start(0)).ok()?;
        let gain = android.gain(file.try_clone().ok()?, self.size);
        let gain = gain.unwrap_or_else(|error| {
            // The photo is complete without it.
            log(&error);
            None
        });
        let extent = gain.as_ref().map(|gain| (gain.extent, gain.ratios));
        let time = start.elapsed().as_millis();
        log(&format!("Gain map {extent:?} in {time} ms"));
        gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a phone, with GRAINLEGIT_PHOTOS naming photos there.
    #[test]
    fn a_region_matches_the_same_part_of_the_whole_photo() {
        let photos = std::env::var("GRAINLEGIT_PHOTOS").unwrap_or_default();
        for path in photos.split_whitespace() {
            let photo = PhotoFile::new(File::open(path).unwrap()).unwrap();
            let [width, height] = photo.size();
            println!("{path}: {width}x{height}");
            let whole = photo.decode([0, 0, width, height], [width, height]);
            let whole = whole.unwrap();
            // Off the centre, so that swapped or turned axes cannot pass.
            let [left, top, w, h] = [width / 8, height / 2, width / 4, height / 5];
            let region = [left, top, left + w, top + h];
            let part = photo.decode(region, [w, h]).unwrap();
            let mut difference = 0;
            for y in 0..h {
                for x in 0..w {
                    let a = ((y * w + x) * 4) as usize;
                    let b = (((top + y) * width + left + x) * 4) as usize;
                    difference += u64::from(part[a].abs_diff(whole[b]));
                }
            }
            let mean = difference as f64 / f64::from(w * h);
            println!("mean difference {mean:.2}");
            assert!(mean < 3.0, "{path}: {mean}");
        }
    }
}
