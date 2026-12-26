//! Runs parts of the app without a screen and times them, on a Mac or a phone.
//!
//! `scripts/perf` starts it and decides what to run and when that is enough; see
//! docs/DEVELOPMENT.md. It sends a JSON object in a line of stdin for each [Command], and gets one
//! back on stdout. A failed command answers with what broke, where, and what ran at that time.

mod difference;
mod photos;
mod scenarios;
mod stage;

use grainlegit_renderer::trace;
use grainlegit_renderer::tune::{self, Settings};
use scenarios::{ALL, Scenario};
use serde_json::{Value, json};
use stage::Stage;
use std::backtrace::Backtrace;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What runs now, for the report of an error.
static DOING: Mutex<String> = Mutex::new(String::new());
/// The first panic of a command, from any thread.
static PANIC: Mutex<Option<Value>> = Mutex::new(None);
/// When the current command has taken too long.
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn doing(what: &str) {
    let mut doing = locked(&DOING);
    doing.clear();
    doing.push_str(what);
}

fn main() {
    let records = std::env::args().any(|argument| argument == "--record");
    if records {
        trace::start();
    }
    std::panic::set_hook(Box::new(|info| {
        let trail = trail(&Backtrace::force_capture().to_string());
        let payload = info.payload_as_str().unwrap_or("a panic without a message");
        eprintln!("{payload}\n{}", trail.join("\n"));
        let place = info.location().map(ToString::to_string);
        let mut first = locked(&PANIC);
        first.get_or_insert_with(|| {
            json!({
                "error": payload,
                "at": place,
                "thread": std::thread::current().name(),
                "trail": trail,
            })
        });
    }));
    std::thread::spawn(watch);
    // Like the thread that has the GPU in the app.
    let gpu = std::thread::Builder::new().name("gpu".into());
    let thread = gpu.spawn(serve).expect("a thread");
    if thread.join().is_err() {
        std::process::exit(1);
    }
}

/// Ends the bench if a command hangs, because nothing else could tell where.
fn watch() {
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if locked(&DEADLINE).is_some_and(|deadline| Instant::now() > deadline) {
            answer(json!({
                "ok": false,
                "kind": "hang",
                "error": "It did not finish in time",
                "doing": *locked(&DOING),
            }));
            std::process::exit(3);
        }
    }
}

fn answer(value: Value) {
    let mut out = std::io::stdout().lock();
    // Without a reader there is nobody left to tell.
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// The calls in our own code, the innermost first.
fn trail(backtrace: &str) -> Vec<String> {
    let mut calls = Vec::new();
    let mut name = "";
    for line in backtrace.lines().map(str::trim) {
        if let Some(place) = line.strip_prefix("at ") {
            let ours = ["renderer/src/", "app/src/", "app/examples/"];
            let start = ours.iter().find_map(|part| place.find(part));
            let bench = place.contains("app/examples/perf/main.rs");
            // The hook itself is on top.
            if let Some(start) = start.filter(|_| !(bench && name.contains("closure"))) {
                calls.push(format!("{} in {name}", &place[start..]));
            }
        } else if let Some((_, rest)) = line.split_once(": ") {
            name = rest;
        }
    }
    calls.truncate(12);
    calls
}

struct Bench {
    adapter: wgpu::Adapter,
    /// The app with different settings, by number.
    stages: BTreeMap<u64, Stage>,
    records: bool,
}

fn serve() {
    let mut bench = None;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        doing("reading a command");
        *locked(&PANIC) = None;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let command: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let seconds = command["limit"].as_f64().unwrap_or(60.0);
            *locked(&DEADLINE) = Some(Instant::now() + Duration::from_secs_f64(seconds));
            let bench = match &mut bench {
                Some(bench) => bench,
                none => none.insert(Bench::open()?),
            };
            bench.run(&command)
        }));
        *locked(&DEADLINE) = None;
        let mut value = match result {
            Ok(Ok(mut value)) => {
                value["ok"] = true.into();
                value
            }
            Ok(Err(error)) => json!({ "ok": false, "kind": "error", "error": error }),
            Err(_) => json!({ "ok": false, "kind": "panic", "error": "a panic" }),
        };
        if value["ok"] == false {
            value["doing"] = locked(&DOING).as_str().into();
        }
        // A thread may have panicked while the command itself returned an error.
        if let Some(Value::Object(panic)) = locked(&PANIC).take() {
            for (key, part) in panic {
                value[&key] = part;
            }
            value["ok"] = false.into();
            value["kind"] = "panic".into();
        }
        answer(value);
    }
}

impl Bench {
    fn open() -> Result<Self, String> {
        doing("looking for a GPU");
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL | wgpu::Backends::VULKAN,
            flags: wgpu::InstanceFlags::empty(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let adapter = pollster::block_on(instance.request_adapter(&options));
        Ok(Self {
            adapter: adapter.map_err(|error| format!("No GPU: {error}"))?,
            stages: BTreeMap::new(),
            records: trace::on(),
        })
    }

    fn run(&mut self, command: &Value) -> Result<Value, String> {
        let text = |key: &str| command[key].as_str();
        let count = |key: &str| command[key].as_u64().unwrap_or(0);
        let variant = count("variant");
        let name = text("do").ok_or("The command has no \"do\"")?;
        if name == "list" {
            let list = ALL.iter().map(|scenario| {
                json!({
                    "name": scenario.name,
                    "about": scenario.about,
                    "usual": scenario.usual,
                    "paced": scenario.pace.is_some(),
                    "live": scenario.live,
                })
            });
            let gpu = self.adapter.get_info();
            return Ok(json!({ "scenarios": list.collect::<Vec<_>>(), "gpu": gpu.name }));
        }
        if name == "open" {
            // Two of the same number would only cost memory.
            self.stages.remove(&variant);
            let values = command["values"].as_object().into_iter().flatten();
            let values =
                values.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.into())));
            let settings = Settings {
                values: values.collect(),
                shaders: text("shaders").map(Into::into),
                capture: None,
            };
            let stage = Stage::new(&self.adapter, settings)?;
            self.stages.insert(variant, stage);
            return Ok(json!({}));
        }
        let stage = self.stages.get_mut(&variant);
        let stage = stage.ok_or("The variant was not opened, or it broke before")?;
        stage.choose(None);
        let scenario = || -> Result<&'static Scenario, String> {
            let name = text("scenario").unwrap_or("");
            let found = ALL.iter().find(|scenario| scenario.name == name);
            found.ok_or_else(|| format!("There is no scenario {name:?}"))
        };
        let (first, steps) = (count("first") as u32, count("steps") as u32);
        Ok(match name {
            "prepare" => {
                stage.prepare(scenario()?)?;
                json!({})
            }
            "burst" => {
                let scenario = scenario()?;
                if self.records {
                    trace::scenario(text("mark").unwrap_or(scenario.name));
                }
                let times = stage.burst(scenario, first, steps);
                trace::scenario("");
                json!({ "times": times?, "unused": tune::unused() })
            }
            "probe" => json!({ "time": stage.probe()? }),
            "settings" => json!({ "known": tune::known() }),
            "picture" => {
                let scenario = scenario()?;
                // What came before must not show.
                stage.prepare(scenario)?;
                stage.burst(scenario, first, 1)?;
                let (size, channels, pixels, file) = stage.picture()?;
                let mut hash = DefaultHasher::new();
                hash.write(&pixels);
                let pixel_hash = hash.finish();
                hash.write(file);
                let failed = |path, error| format!("Could not use {path}: {error}");
                // Without the transparency of the screen.
                let rgb: Vec<u8> = match channels {
                    3 => pixels,
                    _ => pixels
                        .chunks_exact(4)
                        .flat_map(|p| [p[0], p[1], p[2]])
                        .collect(),
                };
                if let Some(path) = text("file") {
                    std::fs::write(path, &rgb).map_err(|error| failed(path, error))?;
                }
                let mut difference = Value::Null;
                if let Some(path) = text("against") {
                    let before = std::fs::read(path).map_err(|error| failed(path, error))?;
                    if let Some((said, drawn)) = difference::between(&before, &rgb, size[0]) {
                        difference = said;
                        if let Some(path) = text("drawn") {
                            std::fs::write(path, drawn).map_err(|error| failed(path, error))?;
                        }
                    }
                }
                json!({
                    "size": size,
                    "difference": difference,
                    "pixels": format!("{pixel_hash:016x}"),
                    "hash": format!("{:016x}", hash.finish()),
                })
            }
            "replay" => {
                let scenario = scenario()?;
                stage.prepare(scenario)?;
                stage.choose(Some(text("pass").unwrap_or("").into()));
                stage.burst(scenario, first, 1)?;
                trace::scenario(text("mark").unwrap_or("replay"));
                let replayed = stage.replay(steps);
                trace::scenario("");
                replayed?;
                json!({ "unused": tune::unused() })
            }
            "save" => {
                stage.save_trace(Path::new(text("file").ok_or("No file")?))?;
                json!({})
            }
            "rest" => {
                stage.rest();
                json!({})
            }
            // For the tests of scripts/perf.
            "fail" => match text("how") {
                Some("panic") => panic!("a panic on purpose"),
                Some("hang") => {
                    doing("hanging on purpose");
                    std::thread::sleep(Duration::from_secs(3600));
                    json!({})
                }
                Some("crash") => std::process::abort(),
                _ => return Err("an error on purpose".into()),
            },
            _ => return Err(format!("There is no command {name:?}")),
        })
    }
}
