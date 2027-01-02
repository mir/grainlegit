//! The tool behind scripts/camera, which says how to use it.
//!
//! The Mac has no internet on the camera's Wi-Fi, so everything also goes to a file for later.
//! Neither has the code, the camera's serial number or its id.

use grainlegit_camera::fake::{self, Fake};
use grainlegit_camera::{
    ANY, Camera, Error, Identity, JPEG, Kind, ObjectInfo, PHONE, PORT, operation, safe_name,
};
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const MIB: u32 = 1024 * 1024;
/// The camera is here on its own Wi-Fi. Otherwise it says where it is.
const ADDRESS: &str = "192.168.1.1";
/// How it tells others on a network that it is there.
const SERVICE: &str = "_ptp._tcp";
/// How many of the latest photos a test looks at.
const LATEST: usize = 40;
/// Where a JPEG has its details and thumbnail.
const HEAD: u32 = 64 * 1024;
/// As many as fit on a phone's screen.
const SCREEN: usize = 12;
const RECONNECTS: usize = 5;
/// A camera takes a moment to notice that a session is over.
const REST: Duration = Duration::from_millis(1200);

/// What dns-sd prints in a while. It never ends by itself.
fn dns_sd(arguments: &[&str]) -> Option<String> {
    let command = Command::new("dns-sd")
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut process = command.ok()?;
    std::thread::sleep(Duration::from_millis(1500));
    process.kill().ok()?;
    String::from_utf8(process.wait_with_output().ok()?.stdout).ok()
}

/// Whether a camera's network profile has a device that it is paired with. Each has room for one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Unpaired,
    Paired,
}

/// A camera on the same network as the Mac.
fn find(service: &str) -> Option<(SocketAddr, State)> {
    let found = dns_sd(&["-B", service, "local."])?;
    let (_, name) = found
        .lines()
        .find(|line| line.contains(" Add "))?
        .split_once(&format!("{service}."))?;
    let reached = dns_sd(&["-L", name.trim(), service, "local."])?;
    let (_, host) = reached.split_once("can be reached at ")?;
    let (host, _) = host.split_once(' ')?;
    // Without the dot at the end of the name.
    let (name, port) = host.rsplit_once(':')?;
    let host = format!("{}:{port}", name.trim_end_matches('.'));
    let address = host.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)?;
    // In its menus for computers and for phones. While it waits, it announces something else.
    let paired = ["apps=$DSC", "apps=NSCC"];
    let paired = paired.iter().any(|apps| reached.contains(apps));
    let state = if paired {
        State::Paired
    } else {
        State::Unpaired
    };
    Some((address, state))
}

/// Writes to the terminal and to a file.
struct Report(File);

impl Report {
    fn say(&mut self, line: impl AsRef<str>) {
        println!("{}", line.as_ref());
        // The terminal has it, whatever happens to the file.
        let _ = writeln!(self.0, "{}", line.as_ref());
    }
}

struct Tool {
    folder: PathBuf,
    address: SocketAddr,
    /// Whether to look for it on the network.
    search: bool,
    state: State,
    identity: Identity,
    report: Report,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// This Mac's id, which cameras know it by. Made once.
fn identity(folder: &Path) -> Result<Identity> {
    let path = folder.join("identity");
    if !path.exists() {
        let mut id = [0; 16];
        File::open("/dev/urandom")?.read_exact(&mut id)?;
        fs::write(&path, id)?;
    }
    let id = fs::read(&path)?;
    Ok(Identity {
        id: id
            .try_into()
            .map_err(|_| "local/camera/identity is broken")?,
        name: "Grainlegit".into(),
    })
}

/// How the Mac's Wi-Fi does, without the names of networks.
fn wifi() -> Option<String> {
    let output = Command::new("system_profiler")
        .arg("SPAirPortDataType")
        .output();
    let text = String::from_utf8(output.ok()?.stdout).ok()?;
    let (_, current) = text.split_once("Current Network Information:")?;
    let (current, _) = current
        .split_once("Other Local Wi-Fi Networks:")
        .unwrap_or((current, ""));
    let wanted = ["PHY Mode:", "Channel:", "Signal / Noise:", "Transmit Rate:"];
    let lines = current.lines().map(str::trim);
    let lines: Vec<_> = lines
        .filter(|line| wanted.iter().any(|name| line.starts_with(name)))
        .take(wanted.len())
        .collect();
    (!lines.is_empty()).then(|| lines.join(", "))
}

fn rate(bytes: usize, time: Duration) -> f64 {
    bytes as f64 / 1e6 / time.as_secs_f64()
}

fn ms(time: Duration) -> String {
    format!("{} ms", time.as_millis())
}

/// The middle and the slowest.
fn times(mut times: Vec<Duration>) -> String {
    times.sort();
    match times[..] {
        [] => "none".into(),
        [.., slowest] => format!(
            "{} each, at most {}",
            ms(times[times.len() / 2]),
            ms(slowest)
        ),
    }
}

/// Keeps what the camera answered apart from a connection that failed.
fn lasting<T>(result: grainlegit_camera::Result<T>) -> Result<std::result::Result<T, Error>> {
    match result {
        Err(error @ Error::Response { .. }) => Ok(Err(error)),
        Err(error) => Err(error.into()),
        Ok(value) => Ok(Ok(value)),
    }
}

/// Reads a whole file in parts of a length, or at once.
fn download(camera: &mut Camera, photo: &ObjectInfo, part: Option<u32>) -> Result<Vec<u8>> {
    let length = photo.length.ok_or("The file is too long")?;
    let mut file = Vec::with_capacity(length as usize);
    let Some(part) = part else {
        camera.read_all(photo.handle, &mut |piece| {
            file.extend_from_slice(piece);
            Ok(())
        })?;
        return Ok(file);
    };
    while file.len() < length as usize {
        let from = file.len() as u32;
        let got = camera.read(
            photo.handle,
            from.into(),
            part.min(length - from),
            &mut |piece| {
                file.extend_from_slice(piece);
                Ok(())
            },
        )?;
        if got == 0 {
            return Err("The file ended early".into());
        }
    }
    Ok(file)
}

impl Tool {
    /// Waits until the camera is there. Does not try to connect, as the camera may count that.
    fn wait(&mut self) -> Result<()> {
        if !self.search {
            return Ok(());
        }
        let start = Instant::now();
        let mut said = 0;
        while start.elapsed() < Duration::from_secs(600) {
            if let Some((address, state)) = find(SERVICE) {
                self.report.say(format!("Found a camera: {state:?}"));
                self.address = address;
                self.state = state;
                return Ok(());
            }
            if said == 0 {
                println!("Waiting for the camera, on its own Wi-Fi or on this network.");
                said = 1;
            } else if said == 1 && start.elapsed() > Duration::from_secs(45) {
                println!(
                    "Still no camera. If the Mac is on its network: turn off any VPN, and allow this \
                     terminal in System Settings > Privacy & Security > Local Network."
                );
                said = 2;
            }
        }
        Err("No camera in 10 minutes".into())
    }

    fn connect(&mut self) -> Result<Camera> {
        let camera = Camera::connect(self.address, &self.identity);
        if matches!(camera, Err(Error::Refused(1))) {
            return Err(
                "The camera refused. In its menu for smart devices, set PHONE=1 and start its \
                        Wi-Fi again. In the one for computers, create a new profile: this one is \
                        paired with another device."
                    .into(),
            );
        }
        Ok(camera?)
    }

    /// Connects, and pairs first if the camera waits for that.
    fn open(&mut self) -> Result<Camera> {
        self.wait()?;
        let start = Instant::now();
        let camera = self.connect()?;
        self.report
            .say(format!("Connected in {}", ms(start.elapsed())));
        if self.state == State::Unpaired {
            return self.pair(camera);
        }
        Ok(camera)
    }

    fn pair(&mut self, mut camera: Camera) -> Result<Camera> {
        let pairing = match camera.start_pairing(false) {
            Ok(pairing) => pairing,
            Err(error @ Error::Response { .. }) => {
                self.report
                    .say(format!("No pairing here: {error}. Going on without."));
                return Ok(camera);
            }
            Err(error) => return Err(error.into()),
        };
        let menu = if pairing.phone { "phones" } else { "computers" };
        self.report.say(format!("Pairing, in the menu for {menu}"));
        println!("\n    The camera should show the code {}.", pairing.code);
        println!("    If it does, confirm on the camera. If not, cancel there.\n");
        let start = Instant::now();
        camera.finish_pairing(&pairing)?;
        self.report
            .say(format!("Confirmed after {}", ms(start.elapsed())));

        let start = Instant::now();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            match Camera::connect(self.address, &self.identity) {
                Ok(camera) => {
                    self.report
                        .say(format!("Connected again after {}", ms(start.elapsed())));
                    return Ok(camera);
                }
                Err(error) if start.elapsed() > Duration::from_secs(120) => {
                    return Err(error.into());
                }
                Err(_) if start.elapsed() > Duration::from_secs(10) => {
                    println!("Waiting. The Mac may have left the camera's Wi-Fi: join it again.");
                }
                Err(_) => {}
            }
        }
    }

    /// The handles of everything on the cards.
    fn handles(&mut self, camera: &mut Camera) -> Result<Vec<u32>> {
        let start = Instant::now();
        let handles = match camera.all_handles(ANY) {
            Ok(handles) => handles,
            Err(error @ Error::Response { .. }) => {
                self.report.say(format!("No files: {error}"));
                self.explore(camera)?
            }
            Err(error) => return Err(error.into()),
        };
        self.report.say(format!(
            "{} files and folders, listed in {}",
            handles.len(),
            ms(start.elapsed())
        ));
        Ok(handles)
    }

    /// Finds out when the cards can be read: after a while, or once an app is in control.
    fn explore(&mut self, camera: &mut Camera) -> Result<Vec<u32>> {
        for step in [
            "at once",
            "after 3 s",
            "with an app in control",
            "3 s after that",
        ] {
            match step {
                "at once" => {}
                "with an app in control" => {
                    let answer = camera.ask(operation::APPLICATION_MODE, &[1]);
                    if let Err(error) = lasting(answer)? {
                        self.report.say(format!("  No control for apps: {error}"));
                    }
                }
                _ => std::thread::sleep(Duration::from_secs(3)),
            }
            self.report.say(format!("Cards {step}:"));
            for list in [operation::GET_CARD_IDS, operation::GET_STORAGE_IDS] {
                let bytes = match lasting(camera.ask(list, &[]))? {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.report.say(format!("  {error}"));
                        continue;
                    }
                };
                let words = bytes.chunks_exact(4).skip(1);
                let cards: Vec<u32> = words
                    .map(|word| u32::from_le_bytes(word.try_into().expect("four bytes")))
                    .collect();
                self.report.say(format!("  {list:#06x} lists {cards:08x?}"));
                for card in cards {
                    let info = lasting(camera.ask(operation::GET_STORAGE_INFO, &[card]))?;
                    let info =
                        info.map_or_else(|e| e.to_string(), |i| format!("{} bytes", i.len()));
                    let files = lasting(camera.handles(card, ANY))?;
                    let count = files
                        .as_ref()
                        .map_or_else(|e| e.to_string(), |f| f.len().to_string());
                    self.report
                        .say(format!("    {card:08x}: details {info}, files {count}"));
                }
            }
            if let Ok(handles) = lasting(camera.all_handles(ANY))? {
                self.report.say(format!("The cards can be read {step}"));
                return Ok(handles);
            }
        }
        Err("The camera has no card that can be read".into())
    }

    /// The last files that the camera lists, the latest first, and how long each took.
    fn latest(
        &mut self,
        camera: &mut Camera,
        handles: &[u32],
        count: usize,
    ) -> Result<(Vec<ObjectInfo>, Vec<Duration>)> {
        let mut files = Vec::new();
        let mut times = Vec::new();
        if let Some(last) = handles.last()
            && let Err(error) = lasting(camera.info(*last))?
        {
            self.report
                .say(format!("No details, so only JPEGs: {error}"));
            return self.without_details(camera, count);
        }
        let mut denied = Vec::new();
        let mut folders = 0;
        for handle in handles.iter().rev() {
            if files.len() == count {
                break;
            }
            let start = Instant::now();
            let info = lasting(camera.info(*handle))?;
            times.push(start.elapsed());
            match info {
                Ok(info) if info.kind == Kind::Folder => folders += 1,
                Ok(info) => files.push(info),
                Err(error) => denied.push((*handle, error)),
            }
        }
        self.report.say(format!(
            "Of the last {}: {} files, {folders} folders, {} denied",
            times.len(),
            files.len(),
            denied.len()
        ));
        for (handle, error) in denied.iter().take(8) {
            self.report.say(format!("  {handle:08x}: {error}"));
        }
        for file in files.iter().take(3) {
            self.report
                .say(format!("  {:08x} is a {:?}", file.handle, file.kind));
        }
        // By when they were taken, which the camera may not go by.
        let sorted = files.is_sorted_by(|a, b| a.taken >= b.taken);
        if !sorted {
            self.report.say("The camera does not list files by time");
            files.sort_by(|a, b| b.taken.cmp(&a.taken));
        }
        Ok((files, times))
    }

    /// The latest photos of a camera that denies more than their length and contents, as it does
    /// while its connection type is Picture transfer.
    fn without_details(
        &mut self,
        camera: &mut Camera,
        count: usize,
    ) -> Result<(Vec<ObjectInfo>, Vec<Duration>)> {
        let mut files = Vec::new();
        let mut times = Vec::new();
        for handle in camera.all_handles(JPEG)?.into_iter().rev().take(count) {
            let start = Instant::now();
            let length = camera.length(handle)?;
            times.push(start.elapsed());
            files.push(ObjectInfo {
                handle,
                kind: Kind::Jpeg,
                length: length.try_into().ok(),
                size: [0; 2],
                name: format!("{handle:08x}.JPG"),
                taken: String::new(),
            });
        }
        Ok((files, times))
    }

    fn list(&mut self) -> Result<()> {
        let mut camera = self.open()?;
        let handles = self.handles(&mut camera)?;
        for file in self.latest(&mut camera, &handles, LATEST)?.0 {
            let [width, height] = file.size;
            let length = file.length.map_or("4 GB or more".into(), |length| {
                format!("{:.1} MB", f64::from(length) / 1e6)
            });
            println!("{}  {width}x{height}  {length}  {}", file.name, file.taken);
        }
        Ok(())
    }

    fn save(&self, photo: &ObjectInfo, file: &[u8]) -> Result<PathBuf> {
        let name = safe_name(&photo.name).ok_or("The photo has a strange name")?;
        let folder = self.folder.join("photos");
        fs::create_dir_all(&folder)?;
        let path = folder.join(name);
        fs::write(&path, file)?;
        Ok(path)
    }

    fn get(&mut self, name: &str) -> Result<()> {
        let mut camera = self.open()?;
        let handles = self.handles(&mut camera)?;
        for handle in handles.into_iter().rev() {
            let photo = camera.info(handle)?;
            if photo.name.eq_ignore_ascii_case(name) {
                let file = download(&mut camera, &photo, Some(4 * MIB))?;
                println!("{}", self.save(&photo, &file)?.display());
                return Ok(());
            }
        }
        Err(format!("There is no {name} on the camera").into())
    }

    /// Runs operations like 1008:2919027e, and says how the camera answers. FIRST and LAST stand for
    /// files. Only those that read, as others could change something on the camera.
    fn ask(&mut self, operations: &[&str]) -> Result<()> {
        const READ: [u16; 17] = [
            0x1001, 0x1004, 0x1005, 0x1007, 0x1008, 0x1009, 0x100A, 0x1014, 0x1015, 0x101B, 0x90C4,
            0x90C7, 0x90C8, 0x9209, 0x9421, 0x9431, 0x9439,
        ];
        /// These change how the camera treats this connection, until it ends.
        const MODE: [u16; 2] = [0x90C2, operation::APPLICATION_MODE];
        let mut camera = self.open()?;
        let handles = camera.all_handles(ANY).unwrap_or_default();
        for text in operations {
            let mut words = text.split(':').map(|word| match word {
                "FIRST" => Ok(handles.first().copied().unwrap_or_default()),
                "LAST" => Ok(handles.last().copied().unwrap_or_default()),
                word => u32::from_str_radix(word, 16),
            });
            let code = words.next().ok_or("No operation")?? as u16;
            let parameters = words.collect::<std::result::Result<Vec<_>, _>>()?;
            if !READ.contains(&code) && !MODE.contains(&code) {
                return Err(format!("{code:#06x} may not only read").into());
            }
            let start = Instant::now();
            let answer = match lasting(camera.ask(code, &parameters))? {
                Ok(data) => format!("{} bytes, {}", data.len(), hex(&data[..data.len().min(48)])),
                Err(error) => error.to_string(),
            };
            self.report
                .say(format!("{text}: {answer} ({})", ms(start.elapsed())));
        }
        Ok(())
    }

    fn test(&mut self) -> Result<()> {
        let mut camera = self.open()?;
        if let Some(wifi) = wifi() {
            self.report.say(format!("The Mac's Wi-Fi: {wifi}"));
        }
        let device = camera.device()?;
        self.report.say(format!(
            "{} with firmware {}",
            device.model, device.firmware
        ));
        let operations: Vec<_> = device
            .operations
            .iter()
            .map(|o| format!("{o:04x}"))
            .collect();
        self.report
            .say(format!("It lists the operations {}", operations.join(" ")));

        let start = Instant::now();
        let handles = self.handles(&mut camera)?;
        let (files, infos) = self.latest(&mut camera, &handles, LATEST)?;
        self.report
            .say(format!("Details of files: {}", times(infos)));
        for (kind, count) in [
            Kind::Jpeg,
            Kind::Heif,
            Kind::Raw,
            Kind::Tiff,
            Kind::Video,
            Kind::Other,
        ]
        .map(|kind| (kind, files.iter().filter(|file| file.kind == kind).count()))
        {
            if count > 0 {
                self.report.say(format!(
                    "  {count} {kind:?} among the latest {}",
                    files.len()
                ));
            }
        }

        let mut thumbs = Vec::new();
        let mut bytes = 0;
        let begin = Instant::now();
        for (index, file) in files.iter().enumerate() {
            let one = Instant::now();
            let thumb = match camera.thumb(file.handle) {
                // The start of a JPEG has a thumbnail too.
                Err(Error::Response { .. }) if file.kind == Kind::Jpeg => {
                    let mut start = Vec::new();
                    let mut write = |piece: &[u8]| {
                        start.extend_from_slice(piece);
                        Ok(())
                    };
                    let read = camera.read(file.handle, 0, HEAD, &mut write);
                    read.map(|_| start)
                }
                thumb => thumb,
            };
            match thumb {
                Ok(thumb) => bytes += thumb.len(),
                Err(error @ Error::Response { .. }) => {
                    self.report
                        .say(format!("No thumbnail of a {:?}: {error}", file.kind));
                }
                Err(error) => return Err(error.into()),
            }
            thumbs.push(one.elapsed());
            if index + 1 == SCREEN.min(files.len()) {
                self.report.say(format!(
                    "The first {} thumbnails took {}, or {} with the list before them",
                    index + 1,
                    ms(begin.elapsed()),
                    ms(start.elapsed())
                ));
            }
        }
        let average = bytes / files.len().max(1) / 1000;
        self.report.say(format!(
            "Thumbnails: {}, {average} kB on average",
            times(thumbs)
        ));
        if let Some(file) = files.iter().find(|file| file.kind != Kind::Video) {
            let start = Instant::now();
            let large = camera
                .large_thumb(file.handle)
                .map(|thumb| thumb.len() / 1000);
            let large = large.map_or_else(|error| error.to_string(), |kb| format!("{kb} kB"));
            self.report.say(format!(
                "A large thumbnail: {large} in {}",
                ms(start.elapsed())
            ));
        }

        let fits = |file: &&ObjectInfo| file.length.is_some_and(|l| l > 0 && l < 200 * MIB);
        let of = |kind| files.iter().filter(fits).find(|file| file.kind == kind);
        let photo = [Kind::Jpeg, Kind::Heif, Kind::Raw, Kind::Tiff]
            .into_iter()
            .find_map(of);
        match photo {
            Some(photo) => self.speed(&mut camera, photo)?,
            None => self
                .report
                .say("No photo to download among the latest files"),
        }
        drop(camera);
        self.reconnect()
    }

    /// Downloads a photo in parts of several lengths, twice each.
    fn speed(&mut self, camera: &mut Camera, photo: &ObjectInfo) -> Result<()> {
        self.report.say(format!(
            "Downloading a {:?} of {:.1} MB, {}x{}",
            photo.kind,
            f64::from(photo.length.unwrap_or_default()) / 1e6,
            photo.size[0],
            photo.size[1]
        ));
        let parts = [Some(1), Some(4), Some(8), None];
        let mut first: Option<Vec<u8>> = None;
        // The second round goes backwards, in case the Wi-Fi gets better or worse.
        for part in parts.into_iter().chain(parts.into_iter().rev()) {
            let start = Instant::now();
            let what = part.map_or("at once".into(), |mib| format!("in parts of {mib} MiB"));
            match download(camera, photo, part.map(|mib| mib * MIB)) {
                Ok(file) => {
                    let speed = rate(file.len(), start.elapsed());
                    let same = first.get_or_insert_with(|| file.clone()) == &file;
                    let note = if same { "" } else { ", BUT WITH OTHER BYTES" };
                    self.report.say(format!("  {speed:.1} MB/s {what}{note}"));
                }
                Err(error) => match error.downcast_ref() {
                    Some(Error::Response { .. }) => self.report.say(format!("  {what}: {error}")),
                    _ => return Err(error),
                },
            }
        }
        if let Some(file) = first {
            if Some(file.len()) != photo.length.map(|length| length as usize) {
                self.report
                    .say("The photo does not have the length that the camera told");
            }
            let path = self.save(photo, &file)?;
            println!("Saved {}", path.display());
        }
        Ok(())
    }

    fn reconnect(&mut self) -> Result<()> {
        let mut connects = Vec::new();
        for _ in 0..RECONNECTS {
            std::thread::sleep(REST);
            let start = Instant::now();
            // One try each: a camera that is stuck gets worse from more.
            self.connect()?.cards()?;
            connects.push(start.elapsed());
        }
        self.report
            .say(format!("{RECONNECTS} reconnects: {}", times(connects)));
        Ok(())
    }
}

fn practice() -> SocketAddr {
    let file = |index: u32| {
        let bytes = (0..3_000_000u32).map(|at| (at.wrapping_mul(index + 7) >> 9) as u8);
        (format!("DSC_{index:04}.JPG"), bytes.collect())
    };
    let files = (1..=20).map(file).collect();
    let state = fake::State {
        files,
        ..fake::State::default()
    };
    Fake::start(state).address
}

fn run() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mut folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/camera");
    let practising = arguments == ["practice"];
    if practising {
        folder = std::env::temp_dir().join(format!("grainlegit-camera-{}", std::process::id()));
    }
    fs::create_dir_all(&folder)?;
    let address = if practising {
        practice()
    } else {
        let address = std::env::var("CAMERA").unwrap_or(ADDRESS.into());
        SocketAddr::new(address.parse::<IpAddr>()?, PORT)
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let path = folder.join(format!("{now}.txt"));
    let mut identity = identity(&folder)?;
    if std::env::var_os("PHONE").is_some() {
        identity.id = PHONE;
    }
    let mut tool = Tool {
        identity,
        report: Report(File::create(&path)?),
        folder: folder.clone(),
        address,
        state: if practising {
            State::Unpaired
        } else {
            State::Paired
        },
        search: !practising && std::env::var_os("CAMERA").is_none(),
    };
    let result = match arguments[..] {
        ["test" | "practice"] => tool.test(),
        ["pair"] => tool.wait().and_then(|()| {
            let camera = tool.connect()?;
            tool.pair(camera).map(drop)
        }),
        ["list"] => tool.list(),
        ["ask", ref operations @ ..] => tool.ask(operations),
        ["get", name] => tool.get(name),
        // To check the search without a camera.
        ["find", service] => {
            println!("{:?}", find(service));
            Ok(())
        }
        _ => Err("Usage: scripts/camera test|pair|list|get NAME|practice".into()),
    };
    if let Err(error) = &result {
        tool.report.say(format!("Failed: {error}"));
    } else if arguments == ["test"] {
        println!("\nDone. You can join your usual Wi-Fi again.");
    }
    if practising {
        fs::remove_dir_all(&folder)?;
    } else {
        println!("Report: {}", path.canonicalize()?.display());
    }
    result
}

fn main() -> ExitCode {
    // The report has the error already.
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
