//! Gets photos from a camera on the same Wi-Fi.
//!
//! One thread has the connection, as a camera serves one thing at a time. What is on the screen goes
//! first, then downloads, and then the details of further photos. When the connection breaks, it
//! looks for the camera again and goes on where it was.

use crate::capture::orientation;
use crate::gallery::{Shot, Wanted, day_number, square};
use crate::photo::upright;
use grainlegit_camera::{
    Camera, Error, Found, Identity, JPEG, ObjectInfo, PHONE, operation, response, safe_name,
};
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// How much of a photo to ask for at once. Cancelling and pictures wait for no more than that.
const PART: u32 = 4 * 1024 * 1024;
/// The start of a photo, which tells how the camera was held. Its thumbnails do not.
const HEAD: u32 = 1024;
/// How many details to read before something else may come in between.
const DETAILS: usize = 8;
/// How often to look for new photos on the camera.
const LOOK_EVERY: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_secs(2);
/// A camera on the present Wi-Fi answers in a tenth of a second. After this, Bluetooth looks too.
const FIRST: Duration = Duration::from_millis(150);
/// How long a connection lasts while nobody looks at the camera.
const AHEAD: Duration = Duration::from_secs(60);
/// How long to wait after the camera refused, once more for each time, and at most. It can refuse
/// for a moment after it changed its network.
const REFUSED: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(10)];
/// How long a camera that was on the present network last time has to come back there. Starting its
/// own Wi-Fi would take it, and the phone, off that network.
const RETURNS: Duration = Duration::from_secs(20);
/// After how many refusals in a row another device must have the profile.
const REFUSALS: u32 = 3;
/// How often the phone may fail to join the camera's own Wi-Fi, for which Android asks each time.
const JOINS: usize = 2;
/// How long the phone may take to join after Android's question is gone.
const ANSWERED: Duration = Duration::from_secs(10);
/// How long a camera may take to answer on its own Wi-Fi.
const ANSWERS: Duration = Duration::from_secs(20);
/// How long the app may take to come back after the phone joined the camera's Wi-Fi.
const RETURN: Duration = Duration::from_secs(5);
/// A camera restarts its network after pairing, and may not know yet that it is paired.
const SETTLE: Duration = Duration::from_secs(60);
/// How often a photo may fail without any progress before the download ends.
const TRIES: usize = 5;

/// How it goes with the camera.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Looking,
    /// The same, but this app has never met a camera, so somebody has to start pairing there.
    New,
    Connecting,
    /// It is asked for its own Wi-Fi, over Bluetooth.
    Waking,
    /// Android and the camera show a code, for Bluetooth.
    Comparing,
    /// The phone joins that Wi-Fi.
    Joining,
    /// The same, but Android asks first.
    Approving,
    /// The camera shows this code too, if it is the right one.
    Pairing(String),
    /// It is paired with something else.
    Taken,
    Failed(String),
    /// The name of the camera.
    Ready(String),
}

pub enum Order {
    Open,
    /// Ends the connection, after the downloads.
    Close,
    /// Somebody may open the screen soon. This connects ahead, but only to a camera on the present
    /// Wi-Fi, and asks for nothing.
    Ahead,
    /// The app is not in front. Android's own questions do this too.
    Pause,
    Pictures(Vec<Wanted>),
    Download(Vec<i64>),
    Cancel,
}

/// What the thread tells about the camera.
pub enum Heard {
    Status(Status),
    /// The photos that are known so far, the latest first, and those that were downloaded before.
    Shots(Vec<Shot>, Vec<i64>),
    Picture(Wanted, Vec<u8>),
    /// How many photos are complete, of how many, and the share of all bytes.
    Progress(usize, usize, f32),
    /// The photos in the phone's library, and why there are no more.
    Done(Vec<i64>, Option<String>),
    /// Somebody has to allow Bluetooth first.
    NeedsBluetooth,
}

/// What only the system can do.
pub trait Phone: Send + 'static {
    fn find(&self, patience: Duration) -> Option<Found>;
    /// Greets a camera nearby in the background, so that [Phone::reach] takes less. Asks nobody for
    /// anything, and leaves the phone on its Wi-Fi. Doing it again changes nothing.
    fn prepare(&mut self);
    /// Goes to the camera's own Wi-Fi, and returns where the camera is there. None if there is no
    /// camera nearby either. `closed` tells whether nobody waits for it any more.
    fn reach(&mut self, closed: &dyn Fn() -> bool) -> Result<Option<SocketAddr>, String>;
    /// Leaves the camera's own Wi-Fi, and what [Phone::prepare] started.
    fn release(&mut self);
    /// The pixels of a JPEG as RGBA, and its size.
    fn decode(&self, jpeg: &[u8]) -> Result<(Vec<u8>, [u32; 2]), String>;
    /// Adds a file to the library, and returns the photo.
    fn keep(&self, file: &Path, name: &str) -> Result<i64, String>;
    fn tell(&self, heard: Heard);
    fn log(&self, message: &str);
}

/// Starts the thread. It keeps its files in this folder.
pub fn start(phone: impl Phone, folder: PathBuf) -> Sender<Order> {
    let (sender, orders) = channel();
    let run = move || {
        let done = std::fs::read_to_string(folder.join("camera-downloaded")).unwrap_or_default();
        let mut link = Link {
            phone,
            folder,
            orders,
            open: false,
            paired: None,
            refused: 0,
            again: Instant::now(),
            ahead: None,
            away: false,
            unjoined: 0,
            known: Vec::new(),
            unread: Vec::new(),
            looked: Instant::now(),
            told: 0,
            wanted: Vec::new(),
            blurred: Vec::new(),
            turned: HashMap::new(),
            downloaded: done.lines().map(str::to_owned).collect(),
            queue: VecDeque::new(),
            current: None,
            kept: Vec::new(),
            bytes: 0,
            failures: 0,
        };
        while link.wait() {
            link.work();
        }
    };
    let thread = std::thread::Builder::new().name("camera".into());
    thread.spawn(run).expect("a thread");
    sender
}

/// Where a camera was that did not need its own Wi-Fi.
pub const PLACE: &str = "camera-place";

fn remember(folder: &Path, address: SocketAddr) {
    // Losing this only makes the next search a little less clever.
    let _ = std::fs::write(folder.join(PLACE), address.ip().to_string());
}

/// Whether the phone is on a network where it found a camera last time.
fn returns(folder: &Path) -> bool {
    let place = std::fs::read_to_string(folder.join(PLACE)).ok();
    let Some(place) = place.and_then(|place| place.parse::<Ipv4Addr>().ok()) else {
        return false;
    };
    let addresses = grainlegit_camera::addresses().unwrap_or_default();
    let network = |address: &Ipv4Addr| address.octets()[..3].to_vec();
    addresses
        .iter()
        .any(|ours| network(ours) == network(&place))
}

/// Files that are there once this app has met a camera.
const MET: [&str; 3] = [PLACE, "camera-paired", "camera-joined"];

pub fn met(folder: &Path) -> bool {
    MET.iter().any(|name| folder.join(name).exists())
}

/// Has the id that cameras know this phone by.
pub const IDENTITY: &str = "camera-identity";

/// Makes ids out of one, which do not give it away at a glance.
pub fn ids(from: u64) -> [[u8; 8]; 3] {
    // This is SplitMix64.
    [1, 2, 3].map(|index: u64| {
        let mut id = from.wrapping_add(index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        id = (id ^ id >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        id = (id ^ id >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        (id ^ id >> 31).to_be_bytes()
    })
}

/// The id that cameras know this phone by. Made once.
fn identity(folder: &Path) -> std::io::Result<Identity> {
    let path = folder.join(IDENTITY);
    let id = match std::fs::read(&path).map(<[u8; 16]>::try_from) {
        Ok(Ok(id)) => id,
        _ => {
            let mut id = [0; 16];
            File::open("/dev/urandom")?.read_exact(&mut id)?;
            std::fs::write(&path, id)?;
            id
        }
    };
    Ok(Identity {
        id,
        name: "Grainlegit".into(),
    })
}

/// The day of a time such as 20270102T153000.
fn day(taken: &str) -> i64 {
    let number = |range: Range<usize>| taken.get(range)?.parse::<i64>().ok();
    match (number(0..4), number(4..6), number(6..8)) {
        (Some(year), Some(month @ 1..=12), Some(date @ 1..=31)) => day_number(year, month, date),
        _ => 0,
    }
}

/// What tells a photo from others, also after the camera numbers them in another way.
fn mark(photo: &ObjectInfo) -> String {
    let length = photo.length.unwrap_or_default();
    format!("{} {} {length}", photo.taken, photo.name)
}

/// Cuts the black bars off a picture that is narrower than its photo.
fn trim(rgba: Vec<u8>, [width, height]: [u32; 2], photo: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
    let rows = (u64::from(width) * u64::from(photo[1])).div_ceil(u64::from(photo[0].max(1))) as u32;
    if rows == 0 || rows + 1 >= height {
        return (rgba, [width, height]);
    }
    let row = width as usize * 4;
    let top = (height - rows).div_ceil(2) as usize;
    // The bars may blur into the picture.
    let (top, rows) = (top + 1, rows.saturating_sub(2).max(1));
    let part = rgba[top * row..(top + rows as usize) * row].to_vec();
    (part, [width, rows])
}

/// A photo that is being downloaded.
struct Current {
    photo: ObjectInfo,
    length: u64,
    there: u64,
    start: Instant,
}

struct Link<P> {
    phone: P,
    folder: PathBuf,
    orders: Receiver<Order>,
    /// Whether the screen for it is open.
    open: bool,
    /// When this paired with the camera, and the code. The camera still shows it while it restarts
    /// its network, and only then somebody can compare them.
    paired: Option<(Instant, String)>,
    /// How often in a row the camera refused, and when to ask again.
    refused: u32,
    again: Instant,
    /// Since when it connects, or stays connected, though nobody looks at the camera.
    ahead: Option<Instant>,
    /// Whether the phone left its Wi-Fi for that of the camera, and should be back soon.
    away: bool,
    /// How often the camera's own Wi-Fi failed since somebody opened the screen.
    unjoined: usize,

    /// The latest first.
    known: Vec<ObjectInfo>,
    /// The latest last.
    unread: Vec<u32>,
    looked: Instant,
    /// How many photos the interface knows of.
    told: usize,
    wanted: Vec<Wanted>,
    /// Those that have only a small picture so far.
    blurred: Vec<Wanted>,
    /// How photos are turned.
    turned: HashMap<u32, i32>,

    downloaded: HashSet<String>,
    queue: VecDeque<ObjectInfo>,
    current: Option<Current>,
    /// The photos of this download that are in the library.
    kept: Vec<i64>,
    /// How many bytes those had.
    bytes: u64,
    failures: usize,
}

/// Only these end a connection. Anything else is about one photo.
fn lost(error: &Error) -> bool {
    matches!(
        error,
        Error::Lost(_) | Error::Nonsense(_) | Error::Refused(_) | Error::Unconfirmed
    )
}

impl<P: Phone> Link<P> {
    fn busy(&self) -> bool {
        self.needed() || self.ahead.is_some_and(|since| since.elapsed() < AHEAD)
    }

    /// Whether somebody waits for the camera.
    fn needed(&self) -> bool {
        self.open || self.downloading()
    }

    fn downloading(&self) -> bool {
        self.current.is_some() || !self.queue.is_empty()
    }

    /// Waits for something to do. Returns false once the app is gone.
    fn wait(&mut self) -> bool {
        while !self.busy() {
            match self.orders.recv() {
                Ok(order) => self.take(order),
                Err(_) => return false,
            }
        }
        true
    }

    /// Takes the orders that arrived, and waits this long for the first. Returns false once the app
    /// is gone.
    fn hear(&mut self, patience: Duration) -> bool {
        match self.orders.recv_timeout(patience) {
            Ok(order) => self.take(order),
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        loop {
            match self.orders.try_recv() {
                Ok(order) => self.take(order),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Open => {
                self.open = true;
                self.ahead = None;
                self.refused = 0;
            }
            Order::Ahead => self.ahead = (!self.away).then(Instant::now),
            Order::Close | Order::Pause => {
                self.ahead = None;
                if matches!(order, Order::Close) {
                    self.unjoined = 0;
                    // Somebody may come back.
                    self.ahead = (!self.away).then(Instant::now);
                }
                self.open = false;
                self.wanted.clear();
                self.blurred.clear();
            }
            Order::Pictures(pictures) => {
                for picture in pictures {
                    // The layer now belongs to this one.
                    self.wanted.retain(|old| old.layer != picture.layer);
                    self.blurred.retain(|old| old.layer != picture.layer);
                    self.wanted.push(picture);
                }
            }
            Order::Download(ids) => {
                let photos = self.known.iter();
                let photos = photos.filter(|photo| ids.contains(&photo.handle.into()));
                let waits = |photo: &&ObjectInfo| {
                    let current = self.current.as_ref().map(|current| &current.photo);
                    current != Some(*photo) && !self.queue.contains(photo)
                };
                let new: Vec<_> = photos.filter(waits).cloned().collect();
                self.queue.extend(new);
                self.failures = 0;
                if self.downloading() {
                    self.progress();
                }
            }
            Order::Cancel => self.finish(None),
        }
    }

    fn status(&self, status: Status) {
        self.phone.tell(Heard::Status(status));
    }

    fn looking(&self) -> Status {
        match met(&self.folder) {
            true => Status::Looking,
            false => Status::New,
        }
    }

    /// The code, while the camera restarts after pairing.
    fn settling(&self) -> Option<&str> {
        let (at, code) = self.paired.as_ref()?;
        (at.elapsed() < SETTLE).then_some(code)
    }

    /// Tells this, unless there is a code to compare.
    fn status_or_code(&self, status: Status) {
        let code = self.settling().map(|code| Status::Pairing(code.into()));
        self.status(code.unwrap_or(status));
    }

    /// Finds the camera and serves the orders, until there is nothing more to do.
    fn work(&mut self) {
        self.search();
        self.phone.release();
    }

    /// Serves the orders over the camera's own Wi-Fi, if it is nearby.
    fn reach(&mut self) {
        let orders = RefCell::new(Vec::new());
        let back = Cell::new(None::<Instant>);
        let downloading = self.downloading();
        let (phone, receiver) = (&mut self.phone, &self.orders);
        let closed = || {
            let mut orders = orders.borrow_mut();
            for order in receiver.try_iter() {
                // Back from Android's question: either it joins now, or somebody declined.
                if matches!(order, Order::Open) {
                    back.set(Some(Instant::now()));
                }
                orders.push(order);
            }
            let declined = back.get().is_some_and(|back| back.elapsed() > ANSWERED);
            declined || !downloading && matches!(orders.last(), Some(Order::Close))
        };
        let reached = phone.reach(&closed);
        for order in orders.into_inner() {
            self.take(order);
        }
        let result = match reached {
            Ok(Some(address)) => {
                // Android's question may still cover the app.
                let end = Instant::now() + RETURN;
                while !self.busy() && Instant::now() < end {
                    if !self.hear(Duration::from_millis(100)) {
                        break;
                    }
                }
                let found = Found {
                    address,
                    paired: true,
                };
                // The network can be there before the camera answers on it.
                let end = Instant::now() + ANSWERS;
                let mut own = true;
                loop {
                    let Err(error) = self.connect(found, own) else {
                        break Ok(());
                    };
                    self.phone.log(&format!("Camera: on its Wi-Fi, {error}"));
                    if Instant::now() > end || !self.busy() {
                        break Err(error.to_string());
                    }
                    if matches!(error, Error::Refused(_)) {
                        own = !own;
                    }
                    self.hear(Duration::from_secs(1));
                }
            }
            Ok(None) => return,
            Err(error) => Err(error),
        };
        self.phone.release();
        if let Err(error) = result {
            self.phone.log(&format!("Camera: {error}"));
            self.unjoined += 1;
            self.status(Status::Failed(error));
            self.hear(RETRY);
        }
    }

    fn search(&mut self) {
        let mut patience = FIRST;
        let mut alone = Instant::now();
        self.status_or_code(self.looking());
        while self.busy() {
            let Some(found) = self.phone.find(patience) else {
                if self.refused < REFUSALS && self.unjoined < JOINS {
                    self.status_or_code(self.looking());
                }
                if !self.hear(Duration::ZERO) {
                    return;
                }
                patience = Duration::from_secs(1);
                let returns = alone.elapsed() < RETURNS && returns(&self.folder);
                let may = self.needed() && self.settling().is_none() && !returns;
                if may && self.unjoined < JOINS {
                    self.away = true;
                    self.reach();
                    self.away = false;
                } else if !self.needed() && !returns {
                    self.phone.prepare();
                }
                continue;
            };
            if self.refused > 0 && found.paired && Instant::now() < self.again {
                // Asking without a pause could upset the camera.
                if !self.hear(Duration::from_millis(200)) {
                    return;
                }
                continue;
            }
            if !found.paired && !self.needed() {
                // Pairing needs somebody to compare the codes.
                if !self.hear(RETRY) {
                    return;
                }
                continue;
            }
            self.phone.release();
            let result = self.connect(found, false);
            alone = Instant::now();
            let Err(error) = result else {
                self.refused = 0;
                continue;
            };
            self.phone.log(&format!("Camera: {error}"));
            match error {
                Error::Refused(1) => {
                    self.refused += 1;
                    self.again = Instant::now() + (REFUSED[0] * self.refused).min(REFUSED[1]);
                    if self.refused >= REFUSALS {
                        self.status(Status::Taken);
                    }
                }

                Error::Lost(_) if self.settling().is_some() => {}
                error => self.status(Status::Failed(error.to_string())),
            }
            if self.downloading() {
                self.failures += 1;
                if self.failures >= TRIES {
                    self.finish(Some("The camera is gone".into()));
                }
            }
            if !self.hear(RETRY) {
                return;
            }
        }
    }

    /// On its own Wi-Fi, where only the phone with the password is, a camera knows every phone by the
    /// same id.
    fn connect(&mut self, found: Found, own: bool) -> Result<(), Error> {
        let mut identity = identity(&self.folder).map_err(Error::Write)?;
        if own {
            identity.id = PHONE;
        }
        if self.refused < REFUSALS {
            self.status_or_code(Status::Connecting);
        }
        let mut camera = Camera::connect(found.address, &identity)?;
        if !found.paired && self.settling().is_none() {
            let pairing = camera.start_pairing(false)?;
            self.status(Status::Pairing(pairing.code.clone()));
            camera.finish_pairing(&pairing)?;
            self.paired = Some((Instant::now(), pairing.code));
            return Ok(());
        }
        let model = camera.device()?.model;
        self.check(&mut camera)?;
        self.known.clear();
        self.unread.clear();
        self.turned.clear();
        self.look(&mut camera)?;
        self.paired = None;
        if own {
            // It does not go back to the other network by itself.
            let _ = std::fs::remove_file(self.folder.join(PLACE));
        } else {
            remember(&self.folder, found.address);
        }
        self.status(Status::Ready(model));
        self.serve(&mut camera)
    }

    /// A camera may have another card by now.
    fn check(&mut self, camera: &mut Camera) -> Result<(), Error> {
        let waiting = self.current.take();
        let mut photos: VecDeque<ObjectInfo> = VecDeque::new();
        let mut same = |photo: &ObjectInfo| match camera.info(photo.handle) {
            Ok(now) => Ok(now == *photo),
            Err(error) if lost(&error) => Err(error),
            Err(_) => Ok(false),
        };
        let mut gone = 0;
        // If this fails on the way, the next connection checks again.
        if let Some(current) = waiting {
            let result = same(&current.photo);
            if matches!(result, Ok(false)) {
                gone += 1;
            } else {
                self.current = Some(current);
            }
            result?;
        }
        for photo in &self.queue {
            if same(photo)? {
                photos.push_back(photo.clone());
            } else {
                gone += 1;
            }
        }
        self.queue = photos;
        if gone > 0 && !self.downloading() {
            self.finish(Some("The photos are not on the camera any more".into()));
        }
        Ok(())
    }

    fn serve(&mut self, camera: &mut Camera) -> Result<(), Error> {
        while self.busy() {
            let idle = self.wanted.is_empty()
                && self.blurred.is_empty()
                && self.unread.is_empty()
                && !self.downloading();
            let patience = match idle {
                true => LOOK_EVERY.saturating_sub(self.looked.elapsed()),
                false => Duration::ZERO,
            };
            if !self.hear(patience) {
                return Ok(());
            }
            if let Some(wanted) = self.wanted.pop() {
                self.picture(camera, wanted, false)?;
            } else if self.known.len() < DETAILS && !self.unread.is_empty() {
                self.details(camera)?;
            } else if let Some(wanted) = self.blurred.pop() {
                self.picture(camera, wanted, true)?;
            } else if self.downloading() {
                self.download(camera)?;
            } else if !self.unread.is_empty() {
                self.details(camera)?;
            } else if self.looked.elapsed() >= LOOK_EVERY {
                self.look(camera)?;
            }
        }
        Ok(())
    }

    /// Looks which photos there are. This is quick, unlike their details.
    fn look(&mut self, camera: &mut Camera) -> Result<(), Error> {
        self.looked = Instant::now();
        let mut handles = match camera.all_handles(JPEG) {
            // Without a card.
            Err(Error::Response {
                code: response::NO_CARD,
                ..
            }) => Vec::new(),
            handles => handles?,
        };
        let there: HashSet<u32> = handles.iter().copied().collect();
        let before = self.known.len();
        self.known.retain(|photo| there.contains(&photo.handle));
        let known: HashSet<u32> = self.known.iter().map(|photo| photo.handle).collect();
        handles.retain(|handle| !known.contains(handle));
        handles.sort_unstable();
        self.unread = handles;
        if self.known.len() != before || there.is_empty() {
            self.tell_shots();
        }
        Ok(())
    }

    /// Reads when some photos were taken, the latest first.
    fn details(&mut self, camera: &mut Camera) -> Result<(), Error> {
        for _ in 0..DETAILS {
            let Some(&handle) = self.unread.last() else {
                break;
            };
            match camera.info(handle) {
                Ok(photo) => self.known.push(photo),
                Err(error) if lost(&error) => return Err(error),
                Err(error) => self.phone.log(&format!("Camera: {error}")),
            }
            self.unread.pop();
        }
        // Two cards have numbers of their own.
        self.known
            .sort_by(|a, b| (&b.taken, b.handle).cmp(&(&a.taken, a.handle)));
        // At first after every few, and then more rarely, as each time takes longer.
        if self.unread.is_empty() || self.known.len() >= self.told + self.told / 4 + DETAILS {
            self.tell_shots();
        }
        Ok(())
    }

    fn tell_shots(&mut self) {
        self.told = self.known.len();
        let shots = self.known.iter().map(|photo| Shot {
            id: photo.handle.into(),
            day: day(&photo.taken),
        });
        let done = self.known.iter();
        let done = done.filter(|photo| self.downloaded.contains(&mark(photo)));
        let done = done.map(|photo| photo.handle.into()).collect();
        self.phone.tell(Heard::Shots(shots.collect(), done));
    }

    /// Loads a small picture, which is there at once, or a sharp one.
    fn picture(&mut self, camera: &mut Camera, wanted: Wanted, sharp: bool) -> Result<(), Error> {
        let handle = wanted.id as u32;
        let read = |camera: &mut Camera, turned: &mut HashMap<u32, i32>| {
            if let Entry::Vacant(place) = turned.entry(handle) {
                let mut head = Vec::new();
                camera.read(handle, 0, HEAD, &mut |piece| {
                    head.extend_from_slice(piece);
                    Ok(())
                })?;
                place.insert(orientation(&head).unwrap_or(1));
            }
            match sharp {
                true => camera.ask(operation::GET_LARGE_THUMB, &[handle]),
                false => camera.thumb(handle),
            }
        };
        let jpeg = match read(camera, &mut self.turned) {
            Ok(jpeg) => jpeg,
            Err(error) if lost(&error) => {
                // For the next connection.
                self.wanted.push(wanted);
                return Err(error);
            }
            Err(error) => {
                self.phone.log(&format!("Camera: {error}"));
                return Ok(());
            }
        };
        match self.phone.decode(&jpeg) {
            Ok((rgba, size)) => {
                let photo = self.known.iter().find(|photo| photo.handle == handle);
                let (rgba, size) = match photo {
                    Some(photo) => trim(rgba, size, photo.size),
                    None => (rgba, size),
                };
                let turned = self.turned.get(&handle).copied().unwrap_or(1);
                let (size, rgba) = upright(size, &rgba, turned);
                self.phone.tell(Heard::Picture(wanted, square(&rgba, size)));
                if sharp && self.blurred.is_empty() {
                    self.phone.log("Camera: all pictures are sharp");
                }
            }
            Err(error) => self.phone.log(&error),
        }
        if !sharp {
            self.blurred.push(wanted);
        }
        Ok(())
    }

    fn part(&self) -> PathBuf {
        self.folder.join("camera-part.jpg")
    }

    fn progress(&self) {
        let (now, length) = self
            .current
            .as_ref()
            .map_or((0, 0), |current| (current.there, current.length));
        let waiting = self.queue.iter();
        let waiting: u64 = waiting
            .map(|p| u64::from(p.length.unwrap_or(u32::MAX)))
            .sum();
        let all = self.bytes + length + waiting;
        let share = (self.bytes + now) as f32 / all.max(1) as f32;
        let left = self.queue.len() + usize::from(self.current.is_some());
        let done = self.kept.len();
        self.phone.tell(Heard::Progress(done, done + left, share));
    }

    /// Ends the downloads, whether or not all are there.
    fn finish(&mut self, error: Option<String>) {
        self.queue.clear();
        self.current = None;
        self.bytes = 0;
        self.failures = 0;
        let _ = std::fs::remove_file(self.part());
        self.phone
            .tell(Heard::Done(std::mem::take(&mut self.kept), error));
    }

    /// Loads the next part of a photo.
    fn download(&mut self, camera: &mut Camera) -> Result<(), Error> {
        let result = self.load_part(camera);
        match result {
            Err(error) if !lost(&error) => {
                self.finish(Some(error.to_string()));
                Ok(())
            }
            result => result,
        }
    }

    fn load_part(&mut self, camera: &mut Camera) -> Result<(), Error> {
        let path = self.part();
        if self.current.is_none() {
            let Some(photo) = self.queue.front() else {
                return Ok(());
            };
            let length = camera.length(photo.handle)?;
            File::create(&path).map_err(Error::Write)?;
            self.current = self.queue.pop_front().map(|photo| Current {
                photo,
                length,
                there: 0,
                start: Instant::now(),
            });
        }
        let Some(current) = &mut self.current else {
            return Ok(());
        };
        if current.there < current.length {
            let file = OpenOptions::new().write(true).open(&path);
            let mut file = file.map_err(Error::Write)?;
            // A part that broke off starts again.
            file.set_len(current.there).map_err(Error::Write)?;
            std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0)).map_err(Error::Write)?;
            let length = (current.length - current.there).min(PART.into()) as u32;
            let handle = current.photo.handle;
            let read = camera.read(handle, current.there, length, &mut |piece| {
                file.write_all(piece)
            })?;
            if read == 0 {
                return Err(Error::Write(std::io::Error::other("it ended too early")));
            }
            current.there += read;
            self.failures = 0;
        }
        if current.there >= current.length {
            let name = safe_name(&current.photo.name).unwrap_or("Camera.JPG");
            let (photo, length) = (current.photo.clone(), current.length);
            let time = current.start.elapsed().as_millis();
            self.phone
                .log(&format!("Camera: {length} bytes in {time} ms"));
            match self.phone.keep(&path, name) {
                Ok(id) => self.kept.push(id),
                Err(error) => {
                    self.finish(Some(error));
                    return Ok(());
                }
            }
            self.bytes += length;
            self.current = None;
            self.remember(&photo);
            if self.queue.is_empty() {
                self.finish(None);
                return Ok(());
            }
        }
        self.progress();
        Ok(())
    }

    fn remember(&mut self, photo: &ObjectInfo) {
        let mark = mark(photo);
        let path = self.folder.join("camera-downloaded");
        let file = OpenOptions::new().create(true).append(true).open(path);
        if let Err(error) = file.and_then(|mut file| writeln!(file, "{mark}")) {
            self.phone.log(&error.to_string());
        }
        self.downloaded.insert(mark);
        self.tell_shots();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grainlegit_camera::fake::{Fake, State};
    use std::sync::{Arc, Mutex};

    struct Mac {
        address: SocketAddr,
        camera: Arc<Mutex<State>>,
        library: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
        tell: Sender<Heard>,
        /// Whether it has only its own Wi-Fi, and how often that fails.
        away: Option<usize>,
        joins: Arc<Mutex<usize>>,
        greetings: Arc<Mutex<usize>>,
    }

    impl Phone for Mac {
        fn find(&self, _: Duration) -> Option<Found> {
            self.away.is_none().then(|| Found {
                address: self.address,
                paired: self.camera.lock().unwrap().paired.is_some(),
            })
        }

        fn prepare(&mut self) {
            *self.greetings.lock().unwrap() += 1;
        }

        fn reach(&mut self, _: &dyn Fn() -> bool) -> Result<Option<SocketAddr>, String> {
            let Some(failures) = self.away else {
                return Ok(None);
            };
            let mut joins = self.joins.lock().unwrap();
            *joins += 1;
            if *joins <= failures {
                return Err("no Wi-Fi".into());
            }
            Ok(Some(self.address))
        }

        fn release(&mut self) {}

        fn decode(&self, _: &[u8]) -> Result<(Vec<u8>, [u32; 2]), String> {
            Ok(([9, 9, 9, 255].repeat(160 * 120), [160, 120]))
        }

        fn keep(&self, file: &Path, name: &str) -> Result<i64, String> {
            let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
            let mut library = self.library.lock().unwrap();
            library.push((name.into(), bytes));
            Ok(library.len() as i64)
        }

        fn tell(&self, heard: Heard) {
            let _ = self.tell.send(heard);
        }

        fn log(&self, message: &str) {
            println!("{message}");
        }
    }

    struct Test {
        fake: Fake,
        library: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
        orders: Sender<Order>,
        heard: Receiver<Heard>,
        joins: Arc<Mutex<usize>>,
        greetings: Arc<Mutex<usize>>,
        folder: PathBuf,
    }

    impl Test {
        fn new(name: &str, state: State) -> Self {
            Self::with(name, state, None)
        }

        fn with(name: &str, state: State, away: Option<usize>) -> Self {
            let folder =
                std::env::temp_dir().join(format!("grainlegit-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let fake = Fake::start(state);
            let library = Arc::default();
            let (tell, heard) = channel();
            let mac = Mac {
                address: fake.address,
                camera: fake.state.clone(),
                library: Arc::clone(&library),
                tell,
                away,
                joins: Arc::default(),
                greetings: Arc::default(),
            };
            Self {
                joins: Arc::clone(&mac.joins),
                greetings: Arc::clone(&mac.greetings),
                folder: folder.clone(),
                fake,
                library,
                orders: start(mac, folder),
                heard,
            }
        }

        /// Waits until this finds what it looks for.
        fn until<T>(&self, mut find: impl FnMut(Heard) -> Option<T>) -> T {
            loop {
                let heard = self.heard.recv_timeout(Duration::from_secs(20));
                if let Some(found) = find(heard.expect("news of the camera")) {
                    return found;
                }
            }
        }
    }

    fn files() -> Vec<(String, Vec<u8>)> {
        let photo =
            |seed: usize, length: usize| (0..length).map(|i| (i * seed >> 7) as u8).collect();
        vec![
            ("DSC_0001.JPG".into(), photo(3, 5_000_000)),
            ("DSC_0002.JPG".into(), photo(5, 9_000_000)),
        ]
    }

    #[test]
    fn photos_arrive_over_the_wifi_of_the_camera() {
        let state = State {
            files: files(),
            paired: Some(PHONE),
            ..State::default()
        };
        let test = Test::with("own-wifi", state, Some(1));
        test.orders.send(Order::Open).unwrap();
        test.until(|heard| match heard {
            Heard::Shots(shots, _) => Some(assert_eq!(shots.len(), 2)),
            _ => None,
        });
        assert_eq!(*test.joins.lock().unwrap(), 2);
    }

    #[test]
    fn a_known_camera_connects_ahead_and_a_new_one_waits() {
        let quiet = Duration::from_millis(1500);
        let test = Test::new("new-ahead", State::default());
        test.orders.send(Order::Ahead).unwrap();
        std::thread::sleep(quiet);
        let news = test.heard.try_iter();
        for heard in news {
            assert!(matches!(heard, Heard::Status(Status::New)));
        }

        // Its own Wi-Fi would take the phone off the present one.
        let test = Test::with("far-ahead", State::default(), Some(0));
        test.orders.send(Order::Ahead).unwrap();
        std::thread::sleep(quiet);
        assert_eq!(*test.joins.lock().unwrap(), 0);
        assert!(*test.greetings.lock().unwrap() > 0);
    }

    #[test]
    fn a_camera_that_used_its_own_wifi_is_not_awaited_elsewhere() {
        let state = State {
            files: files(),
            paired: Some(PHONE),
            ..State::default()
        };
        let test = Test::with("moved", state, Some(0));
        let place = test.folder.join(PLACE);
        std::fs::write(&place, "203.0.113.7").unwrap();
        test.orders.send(Order::Open).unwrap();
        test.until(|heard| matches!(heard, Heard::Status(Status::Ready(_))).then_some(()));
        assert!(!place.exists());
    }

    #[test]
    fn ids_stay_the_same_and_differ() {
        let [first, second, third] = ids(42);
        assert_eq!(ids(42), [first, second, third]);
        assert!(first != second && second != third && ids(43)[0] != first);
    }

    #[test]
    fn android_does_not_ask_forever() {
        let test = Test::with("no-wifi", State::default(), Some(usize::MAX));
        test.orders.send(Order::Open).unwrap();
        std::thread::sleep(RETRY * 4);
        assert_eq!(*test.joins.lock().unwrap(), JOINS);
        // Opening the screen again is another try.
        test.orders.send(Order::Close).unwrap();
        test.orders.send(Order::Open).unwrap();
        std::thread::sleep(RETRY);
        assert!(*test.joins.lock().unwrap() > JOINS);
    }

    #[test]
    fn photos_arrive_from_a_new_camera_though_it_hangs_up() {
        let state = State {
            files: files(),
            cut: Some(1_000_000),
            ..State::default()
        };
        let test = Test::new("import", state);
        test.orders.send(Order::Open).unwrap();
        let code = test.until(|heard| match heard {
            Heard::Status(Status::Pairing(code)) => Some(code),
            _ => None,
        });
        assert_eq!(code, grainlegit_camera::fake::CODE);
        // It stays until the camera is back.
        test.until(|heard| match heard {
            Heard::Status(Status::Ready(_)) => Some(()),
            Heard::Status(status) => {
                assert_eq!(status, Status::Pairing(code.clone()));
                None
            }
            _ => None,
        });
        let shots = test.until(|heard| match heard {
            Heard::Shots(shots, done) => {
                assert!(done.is_empty());
                Some(shots)
            }
            _ => None,
        });
        // 2 January 2027.
        assert_eq!(shots, [2, 1].map(|id| Shot { id, day: 20_820 }));

        let wanted = Wanted { id: 2, layer: 7 };
        test.orders.send(Order::Pictures(vec![wanted])).unwrap();
        let rgba = test.until(|heard| match heard {
            Heard::Picture(picture, rgba) if picture == wanted => Some(rgba),
            _ => None,
        });
        assert!(rgba.iter().all(|value| [9, 255].contains(value)));

        // Leaving the screen does not stop it.
        test.orders.send(Order::Download(vec![1, 2])).unwrap();
        test.orders.send(Order::Close).unwrap();
        let mut last = 0.0;
        let kept = test.until(|heard| match heard {
            Heard::Progress(done, all, share) => {
                assert_eq!(all, 2);
                assert!(done < 2 && share >= last && share < 1.0);
                last = share;
                None
            }
            Heard::Done(kept, error) => {
                assert_eq!(error, None);
                Some(kept)
            }
            _ => None,
        });
        assert_eq!(kept, [1, 2]);
        let mut expected = files();
        expected.reverse();
        assert!(*test.library.lock().unwrap() == expected, "other photos");

        // It lets go of the camera once the app is gone, and knows later what it has.
        test.orders.send(Order::Pause).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while test.fake.state.lock().unwrap().goodbyes == 0 {
            assert!(Instant::now() < end, "the session stays open");
            std::thread::sleep(Duration::from_millis(20));
        }
        // It is there again before somebody looks.
        test.orders.send(Order::Ahead).unwrap();
        let done = test.until(|heard| match heard {
            Heard::Shots(_, done) => Some(done),
            _ => None,
        });
        assert_eq!(done, [2, 1]);
    }

    #[test]
    fn a_download_can_be_cancelled() {
        let mut files = files();
        files[0].1 = vec![1; 60_000_000];
        let state = State {
            files,
            paired: None,
            ..State::default()
        };
        let test = Test::new("cancel", state);
        test.orders.send(Order::Open).unwrap();
        test.until(|heard| matches!(heard, Heard::Shots(..)).then_some(()));
        test.orders.send(Order::Download(vec![1])).unwrap();
        test.until(|heard| matches!(heard, Heard::Progress(..)).then_some(()));
        test.orders.send(Order::Cancel).unwrap();
        let kept = test.until(|heard| match heard {
            Heard::Done(kept, _) => Some(kept),
            _ => None,
        });
        assert!(kept.is_empty());
        assert!(test.library.lock().unwrap().is_empty());
    }

    #[test]
    fn a_camera_of_somebody_else_is_taken() {
        let state = State {
            paired: Some([1; 16]),
            ..State::default()
        };
        let test = Test::new("taken", state);
        test.orders.send(Order::Open).unwrap();
        test.until(|heard| (matches!(heard, Heard::Status(Status::Taken))).then_some(()));
        // It notices by itself when the camera changes its mind.
        let ours = std::fs::read(test.folder.join("camera-identity")).unwrap();
        test.fake.state.lock().unwrap().paired = Some(ours.try_into().unwrap());
        test.until(|heard| (matches!(heard, Heard::Status(Status::Ready(_)))).then_some(()));
    }

    #[test]
    fn a_camera_may_come_back_to_the_network_where_it_was() {
        let folder = std::env::temp_dir().join(format!("grainlegit-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!returns(&folder));
        // From a range that nobody uses.
        remember(&folder, "192.0.2.7:15740".parse().unwrap());
        assert!(!returns(&folder));
        for ours in grainlegit_camera::addresses().unwrap() {
            let [a, b, c, _] = ours.octets();
            remember(&folder, SocketAddr::from(([a, b, c, 200], 15740)));
            assert!(returns(&folder));
        }
    }

    #[test]
    fn bars_come_off() {
        let mut rgba = vec![0; 160 * 120 * 4];
        rgba[160 * 4 * 6..160 * 4 * 114].fill(200);
        let (part, size) = trim(rgba, [160, 120], [6048, 4032]);
        assert_eq!(part.len() as u32, size[0] * size[1] * 4);
        assert!(size[1] > 100 && part.iter().all(|value| *value == 200));
        assert_eq!(trim(vec![0; 16], [2, 2], [2, 2]).1, [2, 2]);
    }
}
