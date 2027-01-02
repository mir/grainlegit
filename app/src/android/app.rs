//! What the app does besides drawing: opens and saves photos, and has threads work for the
//! interface.

use super::bluetooth::Step;
use super::decoder;
use super::gpu::{Message, PageJob, reader};
use super::media::{self, Android};
use super::{Job, log, worker};
use super::{bluetooth, wifi};
use crate::edit::{Edit, Tool};
use crate::export::{Buffered, Format, Job as ExportJob};
use crate::gallery::{Access, Shot, Wanted};
use crate::geometry::Layout;
use crate::import::{self, Heard, Order, Status};
use crate::painter::PAGES;
use crate::photo::{self, Photo, Reader, Source};
use crate::saved::Saved;
use crate::ui::{Notice, Page, Request, Ui};
use grainlegit_camera::Found;
use grainlegit_renderer::{Sample, jpeg::CANCELLED};
use std::collections::HashMap;
use std::fs::File;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often to look for new photos.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long a camera has to answer on the present Wi-Fi before the phone stops joining another.
const SURE: Duration = Duration::from_secs(1);
/// How long an edit rests before it is saved.
pub const SAVE_DELAY: Duration = Duration::from_millis(300);

/// What other threads found out for the interface.
pub enum News {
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
    Camera(Heard),
}

/// What the import from a camera needs of Android.
struct Phone {
    android: Android,
    folder: PathBuf,
    /// Whether somebody was asked for Bluetooth already.
    asked: bool,
    /// Whether the phone tried the Wi-Fi that the camera last told, without asking it again.
    tried: bool,
    /// The camera's own Wi-Fi.
    own: Option<wifi::Joined>,
    /// A camera that is greeted already, or soon.
    ahead: Option<bluetooth::Ahead>,
    tell: Arc<dyn Fn(News) + Send + Sync>,
}

/// Has the name of the camera's Wi-Fi that the phone last joined.
const JOINED: &str = "camera-joined";
/// How long to wait for the Wi-Fi of a camera that may have forgotten the phone. Somebody may have
/// to agree first.
const DOUBT: Duration = Duration::from_secs(25);

impl import::Phone for Phone {
    fn find(&self, patience: Duration) -> Option<Found> {
        let start = Instant::now();
        grainlegit_camera::find(patience).unwrap_or_else(|error| {
            log(&format!("Cannot look for a camera: {error}"));
            // Such as without any network.
            std::thread::sleep(patience.saturating_sub(start.elapsed()));
            None
        })
    }

    fn reach(&mut self, closed: &dyn Fn() -> bool) -> Result<Option<SocketAddr>, String> {
        if !self.android.may_use_bluetooth() {
            if !std::mem::replace(&mut self.asked, true) {
                import::Phone::tell(self, Heard::NeedsBluetooth);
            }
            return Ok(None);
        }
        if !bluetooth::enabled(&self.android) {
            return Ok(None);
        }
        // The camera can turn up on the present Wi-Fi at any time, which is faster than its own.
        let here = Mutex::new(None::<Instant>);
        let done = AtomicBool::new(false);
        let since = || here.lock().ok().and_then(|here| *here);
        let told = bluetooth::told(&self.folder).filter(|_| !self.tried);
        let patience = Duration::from_secs(if told.is_some() { 2 } else { 8 });
        let ahead = self.ahead.take();
        let (phone, tried) = (&*self, self.tried);
        let (tried, joined) = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let found = import::Phone::find(phone, Duration::from_millis(500));
                    if let Ok(mut here) = here.lock() {
                        *here = found.and(here.or_else(|| Some(Instant::now())));
                    }
                    if found.is_some() {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            });
            let result = (|| {
                let status = |status| import::Phone::tell(phone, Heard::Status(status));
                let met = import::met(&phone.folder);
                let step = |step| match step {
                    // Until somebody starts pairing on it, a new camera only hangs up.
                    Step::Found if !met => {}
                    Step::Found => status(Status::Waking),
                    Step::Pairing => status(Status::Comparing),
                };
                let stop = || since().is_some();
                let (android, folder) = (&phone.android, &phone.folder);
                // It looks no longer than this, and there is no need to do that twice.
                let vain = ahead.as_ref().is_some_and(|ahead| ahead.in_vain(patience));
                let ready = ahead.and_then(|ahead| ahead.finish(patience, &step, &stop));
                // The camera may have hung up meanwhile.
                let mut woken = ready.and_then(|ready| {
                    let started = ready.start(folder);
                    started
                        .map_err(|error| log(&format!("Bluetooth: {error}")))
                        .ok()
                });
                if woken.is_none() && !stop() && !(vain && told.is_some()) {
                    let ready = bluetooth::greet(android, folder, patience, true, &step, &stop);
                    match ready.and_then(|ready| ready.map(|it| it.start(folder)).transpose()) {
                        Ok(started) => woken = started,
                        // This goes on by itself once somebody starts pairing.
                        Err(error) if !import::met(folder) => {
                            log(&format!("Bluetooth: {error}"));
                            return (tried, Ok(None));
                        }
                        Err(error) => return (tried, Err(error)),
                    }
                }
                let (tried, wifi, doubt) = match woken {
                    Some((wifi, doubt)) => (false, wifi, doubt),
                    None if stop() => return (tried, Ok(None)),
                    // A camera is silent over Bluetooth while its Wi-Fi is on.
                    None => match told {
                        Some(wifi) => (true, wifi, None),
                        None => return (tried, Ok(None)),
                    },
                };
                let path = folder.join(JOINED);
                let known = std::fs::read_to_string(&path).is_ok_and(|name| name == wifi.name);
                status(if known {
                    Status::Joining
                } else {
                    Status::Approving
                });
                // For a moment the camera's own network can look like the present one.
                let elsewhere = || since().is_some_and(|since| since.elapsed() > SURE);
                let asked = Instant::now();
                let closed = || closed() || doubt.is_some() && asked.elapsed() > DOUBT;
                let mut joined = wifi::join(android, &wifi, known, &closed, &elsewhere);
                match (&joined, doubt) {
                    (Ok(Some(_)), doubt) => {
                        if !known {
                            let _ = std::fs::write(path, &wifi.name);
                        }
                        if let Some(doubt) = doubt {
                            doubt.settle(folder);
                        }
                    }
                    (Err(_), Some(doubt)) => joined = Err(doubt.advice()),
                    _ => {}
                }
                (tried, joined)
            })();
            done.store(true, Ordering::Relaxed);
            result
        });
        self.tried = tried;
        self.own = joined?;
        Ok(self.own.as_ref().and_then(|own| own.camera))
    }

    fn prepare(&mut self) {
        if self.ahead.as_ref().is_some_and(bluetooth::Ahead::cancelled) {
            self.ahead = None;
        }
        if self.ahead.is_none()
            && self.android.may_use_bluetooth()
            && bluetooth::enabled(&self.android)
        {
            self.ahead = bluetooth::Ahead::start(&self.android, &self.folder);
        }
    }

    fn release(&mut self) {
        self.own = None;
        if let Some(ahead) = self.ahead.take() {
            self.ahead = ahead.cancel();
        }
    }

    fn decode(&self, jpeg: &[u8]) -> Result<(Vec<u8>, [u32; 2]), String> {
        decoder::picture(jpeg)
    }

    fn keep(&self, file: &Path, name: &str) -> Result<i64, String> {
        let folder = "Pictures/Grainlegit Camera";
        self.android.add_as(file, name, Format::Jpeg, folder)
    }

    fn tell(&self, heard: Heard) {
        (self.tell)(News::Camera(heard));
    }

    fn log(&self, message: &str) {
        log(message);
    }
}

/// The pictures that the gallery waits for.
#[derive(Default)]
struct Pictures {
    wanted: Mutex<Vec<Wanted>>,
    added: Condvar,
}

impl Pictures {
    /// Starts the threads that load them.
    fn load(android: &Android, tell: &Arc<dyn Fn(News) + Send + Sync>) -> Arc<Self> {
        let pictures = Arc::new(Self::default());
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
        pictures
    }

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
pub struct Session {
    number: u64,
    uri: String,
    seed: u64,
    stored: Edit,
    pub changed: Option<Instant>,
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
pub struct App {
    android: Android,
    folder: PathBuf,
    pub ui: Ui,
    saved: Saved,
    pub session: Option<Session>,
    sessions: u64,
    /// The photos that a swipe moves through.
    album: Vec<i64>,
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
    camera: Sender<Order>,
    /// The state of the library at the last look, and when that was.
    generation: Arc<AtomicI64>,
    pub looked: Instant,
    pictures: Arc<Pictures>,
}

impl App {
    /// Threads report to `tell`, and `renderer` leads to the GPU thread.
    pub fn new(
        android: Android,
        folder: PathBuf,
        saved: Saved,
        tell: Arc<dyn Fn(News) + Send + Sync>,
        renderer: Sender<Message>,
        decoder: Sender<Job>,
    ) -> Self {
        if let Err(error) = bluetooth::keep_ids(&android, &folder) {
            log(&format!("No lasting ids for cameras: {error}"));
        }
        let mut app = Self {
            pictures: Pictures::load(&android, &tell),
            camera: import::start(
                Phone {
                    android: android.clone(),
                    tell: tell.clone(),
                    folder: folder.clone(),
                    asked: false,
                    tried: false,
                    own: None,
                    ahead: None,
                },
                folder.clone(),
            ),
            android,
            ui: Ui::default(),
            saved,
            folder,
            session: None,
            sessions: 0,
            album: Vec::new(),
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
            renderer,
            decoder,
            ahead: worker("ahead"),
            library: worker("library"),
            places: worker("places"),
            generation: Arc::default(),
            looked: Instant::now(),
        };
        app.show_edited();
        app.ui.browse();
        app
    }

    /// Orders what the gallery lacks: pictures, and the names of places.
    pub fn fill_gallery(&mut self) {
        self.pictures.add(self.ui.gallery.take_wanted());
        let wanted = self.ui.camera.take_wanted();
        if !wanted.is_empty() {
            self.order(Order::Pictures(wanted));
        }
        for (day, ids) in self.ui.gallery.take_unplaced() {
            let (android, tell) = (self.android.clone(), self.tell.clone());
            let _ = self.places.send(Box::new(move || {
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
    }

    fn order(&self, order: Order) {
        let _ = self.camera.send(order);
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
    pub fn look(&mut self) {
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

    /// Reads a photo of the library on a thread, and tells the news about it.
    fn load(
        &self,
        thread: &Sender<Job>,
        id: i64,
        seed: u64,
        news: impl FnOnce(Result<Photo, String>) -> News + Send + 'static,
    ) {
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let _ = thread.send(Box::new(move || {
            tell(news(decoder::load(&android, || android.open(id), seed)));
        }));
    }

    /// The open photo, if it is one of the library.
    fn open_id(&self) -> Option<i64> {
        media::id(&self.session.as_ref()?.uri)
    }

    /// Opens a file outside the library.
    pub fn open(&mut self, uri: String, open: impl Fn() -> Result<File, String> + Send + 'static) {
        self.close();
        let (seed, edit) = self
            .saved
            .find(&uri)
            .unwrap_or_else(|| (new_seed(), Edit::default()));
        self.ui.edit(edit.clone(), false);
        let number = self.begin(uri, seed, edit);
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let _ = self.decoder.send(Box::new(move || {
            tell(News::Opened(number, decoder::load(&android, open, seed)));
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
            _ => self.load(&self.decoder, id, seed, move |photo| {
                News::Opened(number, photo)
            }),
        }
        self.arrange();
    }

    /// Shows the photo of the session.
    fn opened(&mut self, photo: Photo) {
        let Some(session) = &mut self.session else {
            return;
        };
        self.ui.open(photo.source.size());
        session.source = Some(photo.source.clone());
        if let Some(id) = media::id(&session.uri) {
            self.decoded.insert(id, Some(photo.clone()));
        }
        let _ = self.renderer.send(Message::Photo(photo));
        self.arrange();
    }

    fn neighbour(&self, step: i32) -> Option<i64> {
        let id = self.open_id()?;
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
                    self.load(&self.ahead, id, seed, move |photo| News::Decoded(id, photo));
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
                frame: edit.framed(Layout::new(photo.source.size(), &edit.geometry).output),
                ready: false,
                edit: edit.clone(),
            });
            let _ = self.renderer.send(Message::Page(PageJob {
                serial: self.serial,
                layer,
                photo,
                edit: edit.native(),
                geometry: edit.geometry,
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
    pub fn save_edit(&mut self, now: bool) {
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

    pub fn close(&mut self) {
        self.save_edit(true);
        self.session = None;
        self.decoded.clear();
        self.neighbours.clear();
        self.show_edited();
    }

    pub fn hear(&mut self, news: News) {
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
                self.album = self.ui.gallery.ids();
                self.arrange();
            }
            News::Library(_, Err(error)) => log(&error),
            News::Lost(ids) => {
                for id in ids {
                    self.forget(id);
                }
            }
            News::Place(day, place) => self.ui.gallery.set_place(day, place),
            News::Picture(picture, rgba) => {
                if self.ui.gallery.loaded(picture) {
                    let _ = self.renderer.send(Message::Picture(picture.layer, rgba));
                }
            }
            News::Camera(heard) => self.hear_camera(heard),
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

    fn hear_camera(&mut self, heard: Heard) {
        match heard {
            Heard::Status(status) => {
                log(&format!("Camera: {status:?}"));
                self.ui.camera.set_status(status);
            }
            Heard::Shots(shots, downloaded) => {
                let today = self.ui.gallery.today();
                self.ui.camera.set_photos(Access::Full, shots, today);
                self.ui.camera.set_edited(downloaded);
            }
            Heard::Picture(picture, rgba) => {
                if self.ui.camera.loaded(picture) {
                    let _ = self.renderer.send(Message::Picture(picture.layer, rgba));
                }
            }
            // An export shows how it goes in the same place.
            Heard::Progress(..) if self.export.is_some() => {}
            Heard::Progress(done, all, share) => {
                let notice = Notice::Downloading(done, all, share);
                self.ui.set_notice(Some(notice));
            }
            Heard::NeedsBluetooth => {
                if let Err(error) = self.android.ask_for_bluetooth() {
                    log(&error);
                }
            }
            Heard::Done(ids, error) => {
                log(&format!("{} photos downloaded, {error:?}", ids.len()));
                self.ui.set_notice(match error {
                    Some(error) => Some(Notice::Failed(error)),
                    None if ids.is_empty() => None,
                    None => Some(Notice::Downloaded(ids)),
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
        // Its grain and print are in the pixels already.
        let edit = Edit::plain().with(Tool::Grain, 0.0);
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
        self.load(&self.decoder, id, seed, move |photo| {
            News::Opened(number, photo)
        });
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

    /// The app is not on the screen any more, so others may use the camera once it has no work.
    pub fn paused(&self) {
        self.order(Order::Pause);
    }

    /// The app came back, perhaps from a question of the system.
    pub fn resumed(&mut self) {
        self.refresh();
        if self.ui.on_camera() {
            self.order(Order::Open);
        } else if self.ui.browsing() {
            self.order(Order::Ahead);
        }
        if let Some(id) = self.replacing.take()
            && self.open_id() == Some(id)
            && self.android.writable(id)
        {
            self.export(Some(id));
        }
    }

    pub fn act(&mut self, request: Request) -> Result<(), String> {
        match request {
            Request::Sample(geometry, at) => {
                let source = self.session.as_ref().and_then(|s| s.source.clone());
                if let Some(source) = source {
                    let tell = self.tell.clone();
                    let read = reader(self.renderer.clone());
                    let _ = self.decoder.send(Box::new(move || {
                        let read: &Reader = &read;
                        let sample = photo::sample(source.as_ref(), &geometry, at, read);
                        tell(News::Sampled(at, sample));
                    }));
                }
            }
            Request::Allow => self.android.ask_for_access()?,
            Request::OpenCamera => self.order(Order::Open),
            Request::CloseCamera => self.order(Order::Close),
            Request::Download(ids) => self.order(Order::Download(ids)),
            Request::CancelDownload => self.order(Order::Cancel),
            Request::Open(id) => {
                self.album = self.ui.gallery.ids();
                self.heading = 1;
                self.show(id, false);
            }
            Request::Turn(step) => {
                if let Some(id) = self.neighbour(step) {
                    self.heading = step;
                    self.show(id, true);
                }
            }
            Request::Save => self.export(None),
            Request::Replace => {
                if let Some(id) = self.open_id() {
                    self.android.ask_to_write(id)?;
                    self.replacing = Some(id);
                }
            }
            Request::CancelSave => {
                if let Some(cancelled) = &self.export {
                    cancelled.store(true, Ordering::Relaxed);
                }
            }
            Request::Share(ids) => self.android.share(&ids)?,
            Request::Delete(ids) => {
                self.android.ask_to_delete(&ids)?;
                self.deleting = ids;
            }
            Request::DeleteOpen => {
                if let Some(id) = self.open_id() {
                    self.android.ask_to_delete(&[id])?;
                    self.deleting = vec![id];
                }
            }
        }
        Ok(())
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
        let _ = self.renderer.send(Message::Export(native, geometry, reply));
        let (android, tell) = (self.android.clone(), self.tell.clone());
        let renderer = self.renderer.clone();
        let format = Format::of(&native);
        let path = self
            .folder
            .join("export")
            .with_extension(format.extension());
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
            let job = ExportJob {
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
                    None => android.add(&path, format),
                    Some(id) => {
                        android.keep_details(id, &path)?;
                        // Stopping halfway through writing would leave a broken photo.
                        if cancelled.load(Ordering::Relaxed) {
                            return Err(CANCELLED.into());
                        }
                        android.replace(id, &path, format, &backup).map(|()| id)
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

fn new_seed() -> u64 {
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    time.as_nanos() as u64
}
