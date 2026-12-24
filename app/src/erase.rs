//! Runs the erase models on threads of their own, so that neither touches nor frames wait.

use crate::geometry::{Geometry, Layout};
use crate::media::Android;
use crate::models::{self, FINDER_FILES, FINDER_SIDE, Finder, Precise, Quick, STOPPED};
use crate::photo::Source;
use crate::removal::{Read, Remover, overview};
use crate::retouch::{Retouch, Store};
use crate::selection::{Mask, Segmentation};
use android_activity::AndroidApp;
use android_activity::ndk::asset::Asset;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

type Result<T> = std::result::Result<T, String>;
type Job = Box<dyn FnOnce() + Send>;

/// What the models found out, with the number of the session or of the view that asked.
pub enum Answer {
    /// The photo is ready to find objects in.
    Looked(u64, Result<()>),
    Found(u64, Result<Segmentation>),
    /// A fill, and whether a better one follows.
    Filled(u64, Result<Retouch>, bool),
    Refined(u64, Result<Retouch>),
    Downloading(f32),
    Downloaded(Result<()>),
}

/// The photo as it is edited, which the models see.
#[derive(Clone)]
pub struct View {
    pub source: Arc<dyn Source>,
    pub geometry: Geometry,
    pub retouches: Vec<Retouch>,
}

/// The models, each opened when it is first needed.
struct Models {
    app: AndroidApp,
    android: Android,
    libraries: PathBuf,
    /// The app's folders that others can see, and that backups leave out.
    outside: PathBuf,
    inside: PathBuf,
    finder: Mutex<Option<Finder>>,
    quick: Mutex<Option<Quick>>,
    precise: Mutex<Option<Precise>>,
}

pub struct Eraser {
    models: Arc<Models>,
    store: Arc<Store>,
    tell: Arc<dyn Fn(Answer) + Send + Sync>,
    read: Arc<dyn Fn(Read) -> Result<Vec<u8>> + Send + Sync>,
    finding: Sender<Job>,
    filling: Sender<Job>,
    refining: Sender<Job>,
    /// The view to look at now. Older ones are not worth the time.
    looking: Arc<AtomicU64>,
    /// Set to stop the download that runs.
    download: Option<Arc<AtomicBool>>,
    /// Whether the phone can run the models for the NPU.
    supported: bool,
    /// Set once the session that wanted OSOR is over.
    over: Arc<AtomicBool>,
}

const OSOR: &str = "osor-sm8850-phase2-1";
const BUNDLED: &str = "models/sm8850/sam31";
const BROKEN: &str = "A model stopped working. Restart the app.";

fn asset(app: &AndroidApp, name: &str) -> Option<Asset> {
    app.asset_manager().open(&CString::new(name).ok()?)
}

impl Models {
    /// Where OSOR is, if it is complete.
    fn osor(&self) -> Option<PathBuf> {
        let folders = [&self.outside, &self.inside].map(|folder| folder.join(OSOR));
        folders.into_iter().find(|folder| models::installed(folder))
    }

    /// Where the files are that find objects. A build may contain them.
    fn sam(&self) -> Result<PathBuf> {
        let complete = |folder: &Path| FINDER_FILES.iter().all(|name| folder.join(name).exists());
        let folder = self.outside.join("sam31");
        if complete(&folder) {
            return Ok(folder);
        }
        let folder = self.inside.join("sam31-sm8850");
        let failed = |error: std::io::Error| format!("Could not store the model: {error}");
        for name in FINDER_FILES {
            let path = folder.join(name);
            let model = asset(&self.app, &format!("{BUNDLED}/{name}"));
            let mut model = model.ok_or("The app came without the selection model")?;
            let size = std::fs::metadata(&path).map(|file| file.len());
            // An update of the app may bring another model.
            if size.ok() != Some(model.length() as u64) {
                let part = folder.join("part");
                std::fs::create_dir_all(&folder).map_err(failed)?;
                let mut file = std::fs::File::create(&part).map_err(failed)?;
                std::io::copy(&mut model, &mut file).map_err(failed)?;
                std::fs::rename(part, path).map_err(failed)?;
            }
        }
        Ok(folder)
    }

    fn finds(&self) -> bool {
        let outside = self.outside.join("sam31");
        FINDER_FILES.iter().all(|name| outside.join(name).exists())
            || asset(&self.app, &format!("{BUNDLED}/{}", FINDER_FILES[2])).is_some()
    }

    fn with_finder<T>(&self, run: impl FnOnce(&mut Finder) -> Result<T>) -> Result<T> {
        let mut finder = self.finder.lock().map_err(|_| BROKEN)?;
        if finder.is_none() {
            let start = Instant::now();
            *finder = Some(Finder::open(&self.sam()?, &self.libraries)?);
            log("Selection model opened", start);
        }
        run(finder.as_mut().ok_or(BROKEN)?)
    }

    fn with_quick<T>(&self, run: impl FnOnce(&Quick) -> Result<T>) -> Result<T> {
        let mut quick = self.quick.lock().map_err(|_| BROKEN)?;
        if quick.is_none() {
            let model = asset(&self.app, "migan.onnx");
            let mut model = model.ok_or("The app came without MI-GAN")?;
            let bytes = model.buffer().map_err(|error| error.to_string())?;
            *quick = Some(Quick::open(bytes)?);
        }
        run(quick.as_ref().ok_or(BROKEN)?)
    }

    fn with_precise<T>(&self, run: impl FnOnce(&mut Precise) -> Result<T>) -> Result<T> {
        let mut precise = self.precise.lock().map_err(|_| BROKEN)?;
        if precise.is_none() {
            let folder = self.osor().ok_or("OSOR is not installed")?;
            *precise = Some(Precise::new(&folder, &self.libraries)?);
        }
        run(precise.as_mut().ok_or(BROKEN)?)
    }
}

fn log(what: &str, start: Instant) {
    crate::android::log(&format!("{what} in {} ms", start.elapsed().as_millis()));
}

impl Eraser {
    /// `worker` starts a thread, and `read` has the GPU answer.
    pub fn new(
        app: &AndroidApp,
        android: &Android,
        store: Arc<Store>,
        worker: impl Fn(&str) -> Sender<Job>,
        tell: Arc<dyn Fn(Answer) + Send + Sync>,
        read: Arc<dyn Fn(Read) -> Result<Vec<u8>> + Send + Sync>,
    ) -> Result<Self> {
        let libraries = android.libraries()?;
        // Qualcomm's loader looks here for the code that runs on the NPU.
        let mut places = libraries.clone().into_os_string();
        if let Some(others) = std::env::var_os("ADSP_LIBRARY_PATH") {
            places.push(";");
            places.push(others);
        }
        // SAFETY: the app calls this before any thread that reads the environment starts.
        unsafe { std::env::set_var("ADSP_LIBRARY_PATH", places) };
        let models = Models {
            app: app.clone(),
            android: android.clone(),
            libraries,
            outside: app.external_data_path().unwrap_or_default(),
            inside: android.unsaved_folder()?,
            finder: Mutex::default(),
            quick: Mutex::default(),
            precise: Mutex::default(),
        };
        Ok(Self {
            supported: android.chip()?.eq_ignore_ascii_case("SM8850"),
            models: Arc::new(models),
            store,
            tell,
            read,
            finding: worker("finding"),
            filling: worker("filling"),
            refining: worker("refining"),
            looking: Arc::default(),
            download: None,
            over: Arc::default(),
        })
    }

    pub fn can_find(&self) -> bool {
        self.supported && self.models.finds()
    }

    /// Whether OSOR would run here but is not there yet.
    pub fn lacks_osor(&self) -> bool {
        self.supported && self.models.osor().is_none()
    }

    /// Opens the models that every removal needs, while nothing else happens.
    pub fn warm_up(&self) {
        let models = self.models.clone();
        if self.can_find() {
            let models = models.clone();
            let _ = self.finding.send(Box::new(move || {
                if let Err(error) = models.with_finder(|_| Ok(())) {
                    crate::android::log(&error);
                }
            }));
        }
        let _ = self.filling.send(Box::new(move || {
            if let Err(error) = models.with_quick(|_| Ok(())) {
                crate::android::log(&error);
            }
        }));
    }

    /// Prepares to find objects in a view, which gets this number.
    pub fn look(&self, number: u64, view: View) {
        self.looking.store(number, Ordering::Relaxed);
        let (models, tell, read) = (self.models.clone(), self.tell.clone(), self.read.clone());
        let looking = self.looking.clone();
        let _ = self.finding.send(Box::new(move || {
            if looking.load(Ordering::Relaxed) != number {
                return;
            }
            let start = Instant::now();
            let source = view.source.as_ref();
            let layout = Layout::new(source.size(), &view.geometry);
            let side = FINDER_SIDE as u32;
            let photo = overview(source, &layout, &view.retouches, side, &*read);
            let done = photo.and_then(|rgb| models.with_finder(|finder| finder.look(number, &rgb)));
            log("Prepared the selection", start);
            tell(Answer::Looked(number, done));
        }));
    }

    /// Finds what is at a place of the view that it looked at last, for a session.
    pub fn find(&self, session: u64, at: [f32; 2]) {
        let (models, tell) = (self.models.clone(), self.tell.clone());
        let looking = self.looking.clone();
        let _ = self.finding.send(Box::new(move || {
            let start = Instant::now();
            let found = models.with_finder(|finder| {
                if finder.seen != Some(looking.load(Ordering::Relaxed)) {
                    return Err("The photo is not ready".into());
                }
                finder.find(at)
            });
            log("Searched for an object", start);
            tell(Answer::Found(session, found));
        }));
    }

    /// A session starts: opens OSOR for it, which takes seconds.
    pub fn begin(&mut self) {
        self.over = Arc::default();
        if self.supported && self.models.osor().is_some() {
            let (models, over) = (self.models.clone(), self.over.clone());
            let _ = self.refining.send(Box::new(move || {
                let start = Instant::now();
                let stopped = || over.load(Ordering::Relaxed);
                match models.with_precise(|precise| precise.preload(&stopped)) {
                    Ok(()) => log("OSOR opened", start),
                    Err(error) => crate::android::log(&format!("OSOR: {error}")),
                }
            }));
        }
    }

    /// The session is over, and nobody waits for its results. OSOR takes too much memory to stay.
    pub fn end(&self) {
        self.over.store(true, Ordering::Relaxed);
        self.release();
    }

    /// Frees OSOR's memory. The next removal opens it again.
    pub fn release(&self) {
        let models = self.models.clone();
        let _ = self.refining.send(Box::new(move || {
            if let Ok(mut precise) = models.precise.lock() {
                *precise = None;
            }
        }));
    }

    /// Frees what the open tool does not need.
    pub fn save_memory(&self) {
        let models = self.models.clone();
        let _ = self.finding.send(Box::new(move || {
            if let Ok(mut finder) = models.finder.lock() {
                *finder = None;
            }
        }));
        let models = self.models.clone();
        let _ = self.filling.send(Box::new(move || {
            if let Ok(mut quick) = models.quick.lock() {
                *quick = None;
            }
        }));
    }

    /// Removes what the mask covers. The better fill follows if OSOR is there.
    pub fn remove(&self, session: u64, view: View, mask: Mask, bounds: [u32; 4]) {
        let (models, tell, read) = (self.models.clone(), self.tell.clone(), self.read.clone());
        let (store, over) = (self.store.clone(), self.over.clone());
        let (refining, supported) = (self.refining.clone(), self.supported);
        let _ = self.filling.send(Box::new(move || {
            if over.load(Ordering::Relaxed) {
                return;
            }
            let start = Instant::now();
            let baked = view.source.baked();
            let source = view.source.clone();
            let layout = Layout::new(source.size(), &view.geometry);
            let remover = Remover {
                source: source.as_ref(),
                layout,
                baked,
                store: &store,
                read: &*read,
            };
            let result = remover
                .prepare(&mask, bounds, &view.retouches)
                .and_then(|prepared| {
                    let fill =
                        models.with_quick(|quick| quick.fill(&prepared.rgb, &prepared.hole))?;
                    let retouch = remover.keep(&prepared, &fill, "migan", false)?;
                    Ok((prepared, retouch))
                });
            log("Removed", start);
            let (prepared, retouch) = match result {
                Ok(result) => result,
                Err(error) => {
                    crate::android::log(&error);
                    let error = "Could not remove the selection".into();
                    return tell(Answer::Filled(session, Err(error), false));
                }
            };
            let better = supported && models.osor().is_some();
            tell(Answer::Filled(session, Ok(retouch), better));
            if !better {
                return;
            }
            let (store, read) = (store.clone(), read.clone());
            let _ = refining.send(Box::new(move || {
                let start = Instant::now();
                let stopped = || over.load(Ordering::Relaxed);
                let result = models
                    .with_precise(|osor| osor.fill(&prepared.rgb, &prepared.hole, &stopped))
                    .and_then(|fill| {
                        log("OSOR filled", start);
                        let remover = Remover {
                            source: source.as_ref(),
                            layout,
                            baked,
                            store: &store,
                            read: &*read,
                        };
                        remover.keep(&prepared, &fill, "osor-phase2", true)
                    });
                log("Refined", start);
                tell(Answer::Refined(session, result));
            }));
        }));
    }

    pub fn download(&mut self) {
        if self.download.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.download = Some(stop.clone());
        let (models, tell) = (self.models.clone(), self.tell.clone());
        let run = move || {
            let folder = models.inside.join(OSOR);
            let progress = |share| tell(Answer::Downloading(share));
            let stopped = || stop.load(Ordering::Relaxed);
            let result = models::download(&models.android, &folder, &progress, &stopped);
            tell(Answer::Downloaded(result));
        };
        let thread = std::thread::Builder::new().name("download".into());
        thread.spawn(run).expect("a thread");
    }

    pub fn cancel_download(&self) {
        if let Some(stop) = &self.download {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// The download ended. Returns what to tell about it, if anything.
    pub fn downloaded(&mut self, result: Result<()>) -> Option<String> {
        self.download = None;
        result.err().filter(|error| error != STOPPED)
    }
}
