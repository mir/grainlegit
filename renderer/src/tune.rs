//! Settings that `scripts/perf` changes without a new build.
//!
//! A setting is a [number] in Rust, a `const` of a shader, or the [format] of images, such as
//! RGBA32FLOAT=rgba16float. Shaders can also come from a folder.
//! Only the feature `tune` has any of this. Without it, everything is as compiled.

use std::borrow::Cow;

/// The text of a shader made from these files of `shaders/`.
pub type Parts = [(&'static str, &'static str)];

#[cfg(not(feature = "tune"))]
mod chosen {
    use super::{Cow, Parts};

    pub fn number(_name: &'static str, usual: u32) -> u32 {
        usual
    }

    pub fn source(parts: &Parts) -> Cow<'static, str> {
        match parts {
            [(_, text)] => Cow::Borrowed(text),
            _ => parts.iter().map(|(_, text)| *text).collect(),
        }
    }

    pub fn format(usual: wgpu::TextureFormat) -> wgpu::TextureFormat {
        usual
    }

    pub fn captures(_pass: &str) -> bool {
        false
    }

    pub fn capturing() -> bool {
        false
    }
}

#[cfg(feature = "tune")]
mod chosen {
    use super::{Cow, Parts};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Settings {
        pub values: BTreeMap<String, String>,
        /// Has files that replace the compiled shaders of the same name.
        pub shaders: Option<PathBuf>,
        /// A pass to keep, so that it can run again by itself.
        pub capture: Option<String>,
    }

    struct State {
        settings: Settings,
        /// Every setting that somebody asked for, with its usual value.
        known: BTreeMap<String, String>,
        used: BTreeSet<String>,
        /// The constants of the shaders in each folder.
        shaders: BTreeMap<(Option<PathBuf>, String), String>,
    }

    static STATE: Mutex<State> = Mutex::new(State {
        settings: Settings {
            values: BTreeMap::new(),
            shaders: None,
            capture: None,
        },
        known: BTreeMap::new(),
        used: BTreeSet::new(),
        shaders: BTreeMap::new(),
    });

    fn state<T>(with: impl FnOnce(&mut State) -> T) -> T {
        // A panic while it was locked is reported by itself.
        with(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }

    /// Uses these settings from now on. What was already compiled keeps its own.
    pub fn choose(settings: Settings) {
        state(|state| state.settings = settings);
    }

    /// Every setting seen so far, with its usual value.
    pub fn known() -> BTreeMap<String, String> {
        state(|state| state.known.clone())
    }

    /// Chosen settings that nothing asked for so far.
    pub fn unused() -> Vec<String> {
        state(|state| {
            let names = state.settings.values.keys();
            names
                .filter(|name| !state.used.contains(*name))
                .cloned()
                .collect()
        })
    }

    pub fn number(name: &'static str, usual: u32) -> u32 {
        let (chosen, shader) = state(|state| {
            state.known.insert(name.into(), usual.to_string());
            let value = state.settings.values.get(name).cloned();
            if value.is_some() {
                state.used.insert(name.into());
            }
            let key = (state.settings.shaders.clone(), name.into());
            (value, state.shaders.get(&key).cloned())
        });
        if let (None, Some(shader)) = (&chosen, shader) {
            assert!(
                shader == usual.to_string(),
                "{name} is {usual} in Rust, but {shader} in the shaders, which then do other work"
            );
        }
        chosen.map_or(usual, |value| match value.parse() {
            Ok(value) => value,
            Err(_) => panic!("the setting {name} is {value:?}, but has to be a whole number"),
        })
    }

    pub fn source(parts: &Parts) -> Cow<'static, str> {
        let folder = state(|state| state.settings.shaders.clone());
        let texts: Vec<String> = parts
            .iter()
            .map(|(name, compiled)| {
                // What layers.rs writes is no file.
                let folder = folder.as_ref().filter(|_| name.ends_with(".wgsl"));
                let Some(path) = folder.map(|folder| folder.join(name)) else {
                    return (*compiled).to_owned();
                };
                std::fs::read_to_string(&path)
                    .unwrap_or_else(|error| panic!("no shader {}: {error}", path.display()))
            })
            .collect();
        let text = with_formats(with_constants(&texts.concat()));
        if let Err(error) = check(&text, parts, &texts) {
            panic!("{error}");
        }
        Cow::Owned(text)
    }

    /// Says what is wrong in which file, which `wgpu` keeps to itself.
    fn check(text: &str, parts: &Parts, texts: &[String]) -> Result<(), String> {
        use wgpu::naga::{SourceLocation, front::wgsl, valid};
        let place = |found: Option<SourceLocation>| {
            let Some(found) = found else {
                return super::label(parts).to_owned();
            };
            let mut line = found.line_number as usize;
            for ((name, _), text) in parts.iter().zip(texts) {
                let lines = text.matches('\n').count();
                if line <= lines {
                    return format!("{name}:{line}:{}", found.line_position);
                }
                line -= lines;
            }
            super::label(parts).to_owned()
        };
        let module = wgsl::parse_str(text).map_err(|error| {
            let at = place(error.location(text));
            format!("{at}: {}", error.emit_to_string_with_path(text, &at))
        })?;
        let all = (valid::ValidationFlags::all(), valid::Capabilities::all());
        let checked = valid::Validator::new(all.0, all.1).validate(&module);
        checked.map(|_| ()).map_err(|error| {
            let at = place(error.location(text));
            format!("{at}: {}", error.emit_to_string_with_path(text, &at))
        })
    }

    const FORMATS: [(&str, wgpu::TextureFormat); 4] = [
        ("rgba8unorm", wgpu::TextureFormat::Rgba8Unorm),
        ("rgba8snorm", wgpu::TextureFormat::Rgba8Snorm),
        ("rgba16float", wgpu::TextureFormat::Rgba16Float),
        ("rgba32float", wgpu::TextureFormat::Rgba32Float),
    ];

    /// The name of a format and the one chosen instead of it.
    fn replaced(name: &str) -> Option<String> {
        let setting = name.to_uppercase();
        state(|state| {
            state.known.insert(setting.clone(), name.into());
            let value = state.settings.values.get(&setting).cloned();
            if value.is_some() {
                state.used.insert(setting);
            }
            value
        })
    }

    /// The format to use for images that usually have this one.
    pub fn format(usual: wgpu::TextureFormat) -> wgpu::TextureFormat {
        let Some((name, _)) = FORMATS.iter().find(|(_, format)| *format == usual) else {
            return usual;
        };
        let Some(chosen) = replaced(name) else {
            return usual;
        };
        let found = FORMATS.iter().find(|(name, _)| *name == chosen);
        let names = FORMATS.map(|(name, _)| name);
        found
            .unwrap_or_else(|| panic!("no image format {chosen:?}, only {names:?}"))
            .1
    }

    fn with_formats(mut text: String) -> String {
        // In two steps, so that formats can change places.
        let chosen = FORMATS.map(|(name, _)| replaced(name).map(|chosen| (name, chosen)));
        for (index, (name, _)) in chosen.iter().flatten().enumerate() {
            text = text.replace(name, &format!("format<{index}>"));
        }
        for (index, (_, chosen)) in chosen.iter().flatten().enumerate() {
            text = text.replace(&format!("format<{index}>"), chosen);
        }
        text
    }

    /// Replaces the constants that have a setting.
    fn with_constants(text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let constant = line
                .strip_prefix("const ")
                .and_then(|rest| rest.split_once(" = "))
                .and_then(|(name, rest)| Some((name, rest.split_once(';')?)));
            let Some((name, (usual, rest))) = constant else {
                result += line;
                continue;
            };
            let plain = usual.trim_end_matches(['u', 'i', 'f']);
            if plain.parse::<f64>().is_err() {
                result += line;
                continue;
            }
            let chosen = state(|state| {
                state.known.insert(name.into(), plain.into());
                let key = (state.settings.shaders.clone(), name.into());
                state.shaders.insert(key, plain.into());
                let value = state.settings.values.get(name).cloned();
                if value.is_some() {
                    state.used.insert(name.into());
                }
                value
            });
            let Some(value) = chosen else {
                result += line;
                continue;
            };
            let whole = !plain.contains('.');
            assert!(
                value.parse::<f64>().is_ok() && !(whole && value.contains('.')),
                "the setting {name} is {value:?}, but the shader has {usual}"
            );
            let point = if whole || value.contains('.') {
                ""
            } else {
                ".0"
            };
            let suffix = &usual[plain.len()..];
            result += &format!("const {name} = {value}{point}{suffix};{rest}");
        }
        result
    }

    /// Whether to keep this pass.
    pub fn captures(pass: &str) -> bool {
        state(|state| state.settings.capture.as_deref() == Some(pass))
    }

    /// Whether to keep any, whose images then must not be used again.
    pub fn capturing() -> bool {
        state(|state| state.settings.capture.is_some())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn settings_replace_constants_and_unknown_ones_show() {
            let value = |name: &str, value: &str| (name.to_owned(), value.to_owned());
            choose(Settings {
                values: BTreeMap::from([
                    value("TUNED", "64"),
                    value("SOFT", "2"),
                    value("NOBODY", "1"),
                ]),
                ..Default::default()
            });
            let text = "const TUNED = 128u; // Lanes\nconst SOFT = 1.5;\nconst OTHER = TUNED;\n";
            let tuned = "const TUNED = 64u; // Lanes\nconst SOFT = 2.0;\nconst OTHER = TUNED;\n";
            assert_eq!(with_constants(text), tuned);
            assert_eq!(unused(), ["NOBODY"]);
            assert_eq!(known()["TUNED"], "128");
            choose(Settings::default());
        }

        #[test]
        fn errors_name_the_file_and_line() {
            let texts = ["const A = 1.0;\n", "fn work() {\n    let a = missing;\n}\n"];
            let parts = [("first.wgsl", texts[0]), ("second.wgsl", texts[1])];
            let error = check(&texts.concat(), &parts, &texts.map(String::from)).unwrap_err();
            assert!(error.starts_with("second.wgsl:2:13: "), "{error}");
            assert!(error.contains("missing"), "{error}");
        }
    }
}

pub use chosen::*;

/// The files of `shaders/` that make up a shader.
macro_rules! shader {
    ($($name:literal),+) => {
        $crate::tune::module(&$crate::tune::parts!($($name),+))
    };
}
pub(crate) use shader;

/// These files, for a shader that also has others.
macro_rules! parts {
    ($($name:literal),+) => {
        [$(($name, include_str!(concat!("shaders/", $name)))),+]
    };
}
pub(crate) use parts;

/// Errors have it, and `scripts/perf` finds the file of a line by it.
fn label(parts: &Parts) -> &'static str {
    match parts {
        [(name, _)] => name,
        #[cfg(feature = "tune")]
        _ => {
            let names: Vec<_> = parts.iter().map(|(name, _)| *name).collect();
            names.join(" + ").leak()
        }
        #[cfg(not(feature = "tune"))]
        _ => parts.first().map_or("no shader", |(name, _)| name),
    }
}

/// A shader, which errors name by its files.
pub fn module(parts: &Parts) -> wgpu::ShaderModuleDescriptor<'static> {
    wgpu::ShaderModuleDescriptor {
        label: Some(label(parts)),
        source: wgpu::ShaderSource::Wgsl(source(parts)),
    }
}
