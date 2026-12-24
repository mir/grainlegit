//! The models that find objects and fill the gaps they leave.

use crate::media::Android;
use crate::ort::{Model, Session, Tensor};
use crate::removal::SIDE;
use crate::retouch::Sha256;
use crate::selection::Segmentation;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

/// Finds the object at a point: SAM 3.1, with its encoder on the NPU and its decoder on the CPU.
pub struct Finder {
    encoder: Session,
    decoder: Session,
    /// The photo that it looked at last.
    pub seen: Option<u64>,
    features: Vec<(String, Tensor)>,
}

/// Side of the photo that [Finder::look] takes.
pub const FINDER_SIDE: usize = 1008;
pub const FINDER_FILES: [&str; 3] = [
    "encoder-sm8850_qnn.bin",
    "click-decoder.onnx",
    "encoder-sm8850.onnx",
];

impl Finder {
    pub fn open(models: &Path, libraries: &Path) -> Result<Self> {
        Ok(Self {
            encoder: Session::open(Model::Npu(&models.join("encoder-sm8850.onnx"), libraries))?,
            decoder: Session::open(Model::Cpu(&models.join("click-decoder.onnx")))?,
            seen: None,
            features: Vec::new(),
        })
    }

    /// Takes RGB pixels of a photo, by whose number [Self::seen] knows it.
    pub fn look(&mut self, number: u64, rgb: &[u8]) -> Result<()> {
        self.seen = None;
        self.features.clear();
        let image = planes(rgb, |v| f32::from(v) * (2.0 / 255.0) - 1.0);
        let image = self.encoder.tensor("image", &image)?;
        self.features = self.encoder.run(&[("image", &image)])?;
        self.seen = Some(number);
        Ok(())
    }

    /// Finds what is at a place of the photo, from 0 to 1.
    pub fn find(&self, at: [f32; 2]) -> Result<Segmentation> {
        const MASK: usize = 288;
        let at = at.map(|v| v.clamp(0.0, 1.0) * FINDER_SIDE as f32);
        let points = Tensor::floats(&[1, 1, 2], &at)?;
        let labels = Tensor::floats(&[1, 1], &[1.0])?;
        let mut inputs = vec![("points", &points), ("labels", &labels)];
        let features = self.features.iter();
        inputs.extend(features.map(|(name, tensor)| (name.as_str(), tensor)));
        let outputs: HashMap<_, _> = self.decoder.run(&inputs)?.into_iter().collect();
        let read = |name: &str| {
            outputs
                .get(name)
                .ok_or_else(|| format!("No {name} from the selection model"))?
                .read()
        };
        // The first mask is for several points. The others are guesses for a single one.
        let scores = read("ious")?;
        let best = (1..4.min(scores.len()))
            .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
            .ok_or("No masks from the selection model")?;
        let masks = read("masks")?;
        let logits = masks
            .chunks_exact(MASK * MASK)
            .nth(best)
            .ok_or("Unexpected masks from the selection model")?;
        Ok(Segmentation {
            size: MASK,
            logits: logits.to_vec(),
            found: read("object")?.first().is_some_and(|&score| score > 0.0),
        })
    }
}

/// Separates the channels of RGB pixels.
fn planes<T>(rgb: &[u8], convert: impl Fn(u8) -> T) -> Vec<T> {
    let channels = 0..3;
    channels
        .flat_map(|c| rgb.iter().skip(c).step_by(3).copied().map(&convert))
        .collect()
}

/// Fills gaps within a blink: MI-GAN on the CPU.
pub struct Quick(Session);

impl Quick {
    pub fn open(model: &[u8]) -> Result<Self> {
        Session::open(Model::Bytes(model)).map(Self)
    }

    /// Takes and returns RGB pixels, [SIDE] wide and high.
    pub fn fill(&self, rgb: &[u8], hole: &[bool]) -> Result<Vec<u8>> {
        let side = SIDE as i64;
        let image = Tensor::bytes(&[1, 3, side, side], &planes(rgb, |v| v))?;
        let keep: Vec<u8> = hole
            .iter()
            .map(|&hole| if hole { 0 } else { 255 })
            .collect();
        let keep = Tensor::bytes(&[1, 1, side, side], &keep)?;
        let outputs = self.0.run(&[("image", &image), ("mask", &keep)])?;
        let filled = outputs.first().ok_or("No picture from MI-GAN")?.1.read()?;
        let plane = SIDE * SIDE;
        if filled.len() != 3 * plane {
            return Err("Unexpected picture from MI-GAN".into());
        }
        let mut result = rgb.to_vec();
        for (index, pixel) in result.chunks_exact_mut(3).enumerate() {
            if hole[index] {
                for (c, value) in pixel.iter_mut().enumerate() {
                    *value = filled[c * plane + index] as u8;
                }
            }
        }
        Ok(result)
    }
}

const ENCODER: &str = "vae-encoder";
const DECODER: &str = "vae-decoder";
const DENOISER: [&str; 10] = [
    "01-down0",
    "02-down1",
    "03-down2-0",
    "04-down2-1",
    "05-middle",
    "06-up0-0",
    "07-up0-1",
    "08-up0-2",
    "09-up1",
    "10-output",
];

/// Fills gaps best: OSOR, an SDXL model in one step, on the NPU.
///
/// Its parts stay open, so only the first removal waits for them. If the NPU cannot hold them all,
/// each one opens for its run only.
pub struct Precise {
    models: PathBuf,
    libraries: PathBuf,
    alpha: f32,
    scale: f32,
    sessions: HashMap<&'static str, Session>,
    one_by_one: bool,
}

pub const STOPPED: &str = "Stopped";

impl Precise {
    pub fn new(models: &Path, libraries: &Path) -> Result<Self> {
        let config: serde_json::Value =
            serde_json::from_str(PIPELINE).map_err(|error| error.to_string())?;
        let number = |name: &str| config[name].as_f64().ok_or("Bad pipeline.json");
        Ok(Self {
            models: models.into(),
            libraries: libraries.into(),
            alpha: number("alpha_cumulative")? as f32,
            scale: number("vae_scale")? as f32,
            sessions: HashMap::new(),
            one_by_one: false,
        })
    }

    /// Opens every part, unless `stopped`.
    pub fn preload(&mut self, stopped: &dyn Fn() -> bool) -> Result<()> {
        for stage in [ENCODER].into_iter().chain(DENOISER).chain([DECODER]) {
            if self.one_by_one || stopped() {
                break;
            }
            self.keep(stage)?;
        }
        Ok(())
    }

    fn open(&self, stage: &str) -> Result<Session> {
        let path = self.models.join(format!("{stage}.onnx"));
        Session::open(Model::Npu(&path, &self.libraries))
    }

    /// Opens a part to stay, if there is room for it.
    fn keep(&mut self, stage: &'static str) -> Result<()> {
        if self.one_by_one || self.sessions.contains_key(stage) {
            return Ok(());
        }
        match self.open(stage) {
            Ok(session) => {
                self.sessions.insert(stage, session);
            }
            Err(error) if self.sessions.is_empty() => return Err(error),
            Err(_) => {
                self.sessions.clear();
                self.one_by_one = true;
            }
        }
        Ok(())
    }

    fn run(
        &mut self,
        stage: &'static str,
        values: &HashMap<String, Vec<f32>>,
    ) -> Result<Vec<(String, Vec<f32>)>> {
        self.keep(stage)?;
        let opened;
        let session = match self.sessions.get(stage) {
            Some(session) => session,
            None => {
                opened = self.open(stage)?;
                &opened
            }
        };
        let inputs: Vec<_> = session
            .inputs()
            .map(|name| {
                let values = values
                    .get(name)
                    .ok_or_else(|| format!("{stage} has no input {name}"))?;
                Ok((name, session.tensor(name, values)?))
            })
            .collect::<Result<_>>()?;
        let inputs: Vec<_> = inputs.iter().map(|(name, value)| (*name, value)).collect();
        let outputs = session.run(&inputs)?.into_iter();
        outputs
            .map(|(name, tensor)| Ok((name, tensor.read()?)))
            .collect()
    }

    /// Takes and returns RGB pixels, [SIDE] wide and high. Checks between the parts whether it was
    /// `stopped`.
    pub fn fill(
        &mut self,
        rgb: &[u8],
        hole: &[bool],
        stopped: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        const LATENT: usize = SIDE / 8;
        const PLANE: usize = LATENT * LATENT;
        const LATENTS: usize = 4 * PLANE;
        let single = |name: &str, values| HashMap::from([(name.to_owned(), values)]);
        let find = |outputs: Vec<(String, Vec<f32>)>, name: &str, count: usize| {
            let mut outputs = outputs.into_iter();
            let found = outputs.find(|(other, _)| other == name);
            let values = found.map(|(_, values)| values);
            values
                .filter(|values| values.len() == count)
                .ok_or_else(|| format!("OSOR gave no {name}"))
        };
        let check = || {
            if stopped() {
                Err(STOPPED.to_owned())
            } else {
                Ok(())
            }
        };
        check()?;
        let image = planes(rgb, |v| f32::from(v) / 127.5 - 1.0);
        let moments = self.run(ENCODER, &single("image", image))?;
        let moments = find(moments, "moments", 2 * LATENTS)?;
        let mut random = Random::new(42);
        let photo: Vec<f32> = (0..LATENTS)
            .map(|i| {
                let deviation = (0.5 * f64::from(moments[i + LATENTS]).clamp(-30.0, 20.0)).exp();
                let value = f64::from(moments[i]) + deviation * random.normal();
                (value * f64::from(self.scale)) as f32
            })
            .collect();
        let (signal, noise) = (self.alpha.sqrt(), (1.0 - self.alpha).sqrt());
        let noised: Vec<f32> = photo
            .iter()
            .map(|v| (f64::from(v * signal) + random.normal() * f64::from(noise)) as f32)
            .collect();
        // The noised photo, the hole and the photo. A cell of the hole counts if any pixel does.
        let mut cells = vec![0.0; PLANE];
        for index in (0..hole.len()).filter(|&index| hole[index]) {
            cells[index / SIDE / 8 * LATENT + index % SIDE / 8] = 1.0;
        }
        let latent = [&noised[..], &cells, &photo].concat();
        let mut values = single("latent", latent);
        for stage in DENOISER {
            check()?;
            let outputs = self.run(stage, &values)?;
            values.extend(outputs);
        }
        let result = values.remove("eps_alpha").into_iter();
        let result = result.map(|values| ("eps_alpha".to_owned(), values));
        let result = find(result.collect(), "eps_alpha", LATENTS + PLANE)?;
        let refined = (0..LATENTS).map(|i| {
            let share = 1.0 / (1.0 + (-result[LATENTS + i % PLANE]).exp());
            let clean = (noised[i] - noise * result[i]) / signal;
            (clean * share + photo[i] * (1.0 - share)) / self.scale
        });
        let refined = refined.collect();
        check()?;
        let decoded = self.run(DECODER, &single("latent", refined))?;
        let decoded = find(decoded, "image", 3 * SIDE * SIDE)?;
        if !decoded.iter().all(|v| v.is_finite()) {
            return Err("OSOR gave broken pixels".into());
        }
        let area = SIDE * SIDE;
        let quantize = |v: f32| ((v + 1.0) / 2.0 * 255.0).round().clamp(0.0, 255.0) as u8;
        Ok((0..area)
            .flat_map(|i| [0, 1, 2].map(|c| quantize(decoded[c * area + i])))
            .collect())
    }
}

/// Java's Random, so that a removal looks as in the Kotlin app.
struct Random {
    state: i64,
    spare: Option<f64>,
}

impl Random {
    fn new(seed: i64) -> Self {
        Self {
            state: (seed ^ 0x5_deec_e66d) & ((1 << 48) - 1),
            spare: None,
        }
    }

    fn bits(&mut self, count: u32) -> i64 {
        self.state = (self.state.wrapping_mul(0x5_deec_e66d) + 0xb) & ((1 << 48) - 1);
        self.state >> (48 - count)
    }

    fn uniform(&mut self) -> f64 {
        let high = self.bits(26) << 27;
        (high + self.bits(27)) as f64 / (1_i64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        if let Some(spare) = self.spare.take() {
            return spare;
        }
        loop {
            let [a, b] = [(); 2].map(|()| 2.0 * self.uniform() - 1.0);
            let square = a * a + b * b;
            if square < 1.0 && square != 0.0 {
                let scale = (-2.0 * square.ln() / square).sqrt();
                self.spare = Some(b * scale);
                return a * scale;
            }
        }
    }
}

// The small files of OSOR. The large ones are a download.

macro_rules! osor {
    ($name:literal) => {
        concat!(
            "../../android/app/src/main/assets/models/osor-sm8850/",
            $name
        )
    };
}

const PIPELINE: &str = include_str!(osor!("pipeline.json"));
/// The archive, name, size and digest of every large file.
const CONTEXTS: &str = include_str!(osor!("contexts.tsv"));
const WRAPPERS: [(&str, &[u8]); 12] = [
    (
        "vae-encoder.onnx",
        include_bytes!(osor!("vae-encoder.onnx")),
    ),
    ("01-down0.onnx", include_bytes!(osor!("01-down0.onnx"))),
    ("02-down1.onnx", include_bytes!(osor!("02-down1.onnx"))),
    ("03-down2-0.onnx", include_bytes!(osor!("03-down2-0.onnx"))),
    ("04-down2-1.onnx", include_bytes!(osor!("04-down2-1.onnx"))),
    ("05-middle.onnx", include_bytes!(osor!("05-middle.onnx"))),
    ("06-up0-0.onnx", include_bytes!(osor!("06-up0-0.onnx"))),
    ("07-up0-1.onnx", include_bytes!(osor!("07-up0-1.onnx"))),
    ("08-up0-2.onnx", include_bytes!(osor!("08-up0-2.onnx"))),
    ("09-up1.onnx", include_bytes!(osor!("09-up1.onnx"))),
    ("10-output.onnx", include_bytes!(osor!("10-output.onnx"))),
    (
        "vae-decoder.onnx",
        include_bytes!(osor!("vae-decoder.onnx")),
    ),
];
pub const LICENSE: &str =
    include_str!("../../android/app/src/main/assets/licenses/OSOR-SDXL-Model.txt");
const RELEASE: &str = "https://github.com/mir/grainlegit/releases/download/v0.6";

struct Context {
    archive: &'static str,
    name: &'static str,
    size: u64,
    digest: &'static str,
}

fn contexts() -> impl Iterator<Item = Context> {
    CONTEXTS.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        Some(Context {
            archive: parts.next()?,
            name: parts.next()?,
            size: parts.next()?.parse().ok()?,
            digest: parts.next()?.trim(),
        })
    })
}

fn size(path: &Path) -> Option<u64> {
    Some(std::fs::metadata(path).ok()?.len())
}

/// Whether OSOR is complete in a folder.
pub fn installed(folder: &Path) -> bool {
    WRAPPERS.iter().all(|(name, _)| folder.join(name).exists())
        && contexts().all(|context| size(&folder.join(context.name)) == Some(context.size))
}

/// Downloads what is missing of OSOR. `progress` takes the share that is there.
pub fn download(
    android: &Android,
    folder: &Path,
    progress: &dyn Fn(f32),
    stopped: &dyn Fn() -> bool,
) -> Result<()> {
    let failed = |error: std::io::Error| format!("Could not store OSOR: {error}");
    std::fs::create_dir_all(folder).map_err(failed)?;
    let there = |context: &Context| size(&folder.join(context.name)) == Some(context.size);
    let missing: Vec<_> = contexts().filter(|context| !there(context)).collect();
    let bytes: u64 = missing.iter().map(|context| context.size).sum();
    if bytes > android.free_space(folder)? {
        return Err("Free more space and try the OSOR download again".into());
    }
    let total: u64 = contexts().map(|context| context.size).sum();
    let mut received = total - bytes;
    let mut archives: Vec<_> = missing.iter().map(|context| context.archive).collect();
    archives.sort_unstable();
    archives.dedup();
    for archive in archives {
        let url = format!("{RELEASE}/grainlegit-osor-sm8850-{archive}.zip");
        let mut pending: Vec<_> = missing
            .iter()
            .filter(|context| context.archive == archive)
            .collect();
        // The file that is being written, its digest and its size so far.
        let mut current: Option<(&Context, std::fs::File, Sha256, u64)> = None;
        let mut told = -1;
        let mut take = |entry: Option<&str>, data: &[u8]| -> Result<bool> {
            if stopped() {
                return Err(STOPPED.into());
            }
            if let Some((context, file, digest, written)) = &mut current {
                file.write_all(data).map_err(failed)?;
                digest.add(data);
                *written += data.len() as u64;
                received += data.len() as u64;
                if *written > context.size {
                    return Err(format!("{} is too large", context.name));
                }
                let percent = (received * 100 / total) as i32;
                if percent != told {
                    told = percent;
                    progress(received as f32 / total as f32);
                }
            }
            // Data only ends with the next entry, or with the archive.
            if data.is_empty()
                && let Some((context, file, digest, written)) = current.take()
            {
                file.sync_all().map_err(failed)?;
                let part = folder.join(format!("{}.part", context.name));
                if written != context.size || digest.finish() != context.digest {
                    let _ = std::fs::remove_file(&part);
                    return Err(format!("{} arrived damaged", context.name));
                }
                std::fs::rename(part, folder.join(context.name)).map_err(failed)?;
            }
            if let Some(entry) = entry {
                let place = pending.iter().position(|context| context.name == entry);
                if let Some(place) = place {
                    let context = pending.remove(place);
                    let part = folder.join(format!("{entry}.part"));
                    let file = std::fs::File::create(part).map_err(failed)?;
                    current = Some((context, file, Sha256::default(), 0));
                }
            }
            Ok(current.is_some() || !pending.is_empty())
        };
        let result = android.unzip(&url, &mut take);
        let unfinished = current.map(|(context, ..)| format!("{}.part", context.name));
        if let Some(part) = &unfinished {
            let _ = std::fs::remove_file(folder.join(part));
        }
        result?;
        if unfinished.is_some() || !pending.is_empty() {
            return Err("An OSOR download is incomplete".into());
        }
    }
    for (name, bytes) in WRAPPERS {
        std::fs::write(folder.join(name), bytes).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_numbers_match_java() {
        // Of new java.util.Random(42).nextGaussian().
        let mut random = Random::new(42);
        let numbers = [(); 3].map(|()| random.normal());
        let expected = [1.1419053154730547, 0.9194079489827879, -0.9498666368908959];
        for (number, expected) in numbers.iter().zip(expected) {
            assert!((number - expected).abs() < 1e-12, "{numbers:?}");
        }
        assert_eq!(contexts().count(), 12);
    }
}
