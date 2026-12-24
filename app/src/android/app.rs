//! What the app does besides drawing: opens and saves photos, and has threads work for the
//! interface.

use super::decoder;
use super::erase::{Answer, Eraser, View};
use super::gpu::{Message, PageJob, reader};
use super::media::{self, Android};
use super::models::LICENSE;
use super::{Job, log, worker};
use crate::edit::{Edit, Tool};
use crate::export::{Buffered, Job as ExportJob};
use crate::gallery::{Access, Shot, Tab, Wanted};
use crate::geometry::{Geometry, Layout};
use crate::painter::PAGES;
use crate::photo::{self, Photo, Source};
use crate::removal::Reader;
use crate::retouch::Retouch;
use crate::saved::Saved;
use crate::state::{Brush, Work};
use crate::ui::{Notice, Osor, Page, Request, Ui};
use grainlegit_renderer::{Sample, jpeg::CANCELLED};
use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often to look for new photos.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long a photo shows before models open for it.
const WARM_DELAY: Duration = Duration::from_millis(500);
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
    Models(Answer),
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

/// Whether the models that every removal needs are open.
pub enum Warmth {
    Cold,
    /// They open at this time.
    Due(Instant),
    Warm,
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
    pub looked: Instant,
    pictures: Arc<Pictures>,
    pub eraser: Eraser,
    /// The number of the erase session that the models know of.
    pub erasing: Option<u64>,
    /// The last view that they looked at, by the number of the photo's session, and its number.
    looked_at: Option<(u64, Geometry, Vec<Retouch>)>,
    looks: u64,
    pub models: Warmth,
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
        eraser: Eraser,
    ) -> Self {
        let mut ui = Ui::default();
        ui.can_find = eraser.can_find();
        ui.license = LICENSE;
        if eraser.lacks_osor() {
            ui.osor = Osor::Missing(None);
        }
        let mut app = Self {
            pictures: Pictures::load(&android, &tell),
            android,
            ui,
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
            renderer,
            decoder,
            ahead: worker("ahead"),
            library: worker("library"),
            places: worker("places"),
            generation: Arc::default(),
            looked: Instant::now(),
            eraser,
            erasing: None,
            looked_at: None,
            looks: 0,
            models: Warmth::Cold,
        };
        app.show_edited();
        app.ui.browse();
        app
    }

    /// Orders what the gallery lacks: pictures, and the names of places.
    pub fn fill_gallery(&mut self) {
        self.pictures.add(self.ui.gallery.take_wanted());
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
    pub fn prepare_erase(&mut self) {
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
            if matches!(self.models, Warmth::Due(at) if at <= Instant::now()) {
                self.models = Warmth::Warm;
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
        if !matches!(self.models, Warmth::Warm) {
            self.models = Warmth::Due(Instant::now() + WARM_DELAY);
        }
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

    /// The app came back, perhaps from a question of the system.
    pub fn resumed(&mut self) {
        self.refresh();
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
                    let retouches = self.ui.state.edit.retouches.clone();
                    let read = reader(self.renderer.clone());
                    let _ = self.decoder.send(Box::new(move || {
                        let read: &Reader = &read;
                        let sample =
                            photo::sample(source.as_ref(), &geometry, &retouches, at, read);
                        tell(News::Sampled(at, sample));
                    }));
                }
            }
            Request::Find(at) => {
                if let Some(erase) = &self.ui.state.erase {
                    self.eraser.find(erase.number, at);
                }
            }
            Request::Remove => {
                let erase = self.ui.state.erase.as_ref();
                if let (Some(erase), Some(view)) = (erase, self.view())
                    && let Some(bounds) = erase.selection.bounds
                {
                    let mask = erase.selection.mask.clone();
                    self.eraser.remove(erase.number, view, mask, bounds);
                }
            }
            Request::Download => self.eraser.download(),
            Request::CancelDownload => self.eraser.cancel_download(),
            Request::Allow => self.android.ask_for_access()?,
            Request::Open(id) => {
                self.edited = self.ui.gallery.tab == Tab::Edited;
                self.album = self.ui.gallery.ids(self.ui.gallery.tab);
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

fn new_seed() -> u64 {
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    time.as_nanos() as u64
}
