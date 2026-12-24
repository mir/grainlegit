//! The edits of recent photos, in the format of the Kotlin app's recent edits.

use crate::edit::Edit;
use crate::retouch::Retouch;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const LIMIT: usize = 30;

pub struct Saved {
    path: PathBuf,
    /// The latest first.
    entries: Vec<Value>,
}

impl Saved {
    /// A missing or damaged file counts as empty.
    pub fn open(path: PathBuf) -> Self {
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self { path, entries }
    }

    /// Takes over the edits from the Kotlin app's preferences, unless there are newer ones.
    pub fn import(&mut self, preferences: &Path) -> Result<(), String> {
        if self.path.exists() {
            return Ok(());
        }
        let Ok(preferences) = std::fs::read_to_string(preferences) else {
            return Ok(());
        };
        let start = "<string name=\"recent-edits\">";
        let stored = preferences.split_once(start);
        let Some((stored, _)) = stored.and_then(|(_, rest)| rest.split_once("</string>")) else {
            return Ok(());
        };
        self.entries = serde_json::from_str(&plain(stored))
            .map_err(|error| format!("Could not read the edits of the last version: {error}"))?;
        self.write()
    }

    /// The seed and edit of a photo.
    pub fn find(&self, uri: &str) -> Option<(u64, Edit)> {
        let entry = self.entries.iter().find(|entry| entry["uri"] == uri)?;
        let edit = serde_json::from_str(entry["edit"].as_str()?).ok()?;
        Some((entry["seed"].as_i64()? as u64, Edit::restore(&edit)?))
    }

    pub fn store(&mut self, uri: &str, title: &str, seed: u64, edit: &Edit) -> Result<(), String> {
        self.entries.retain(|entry| entry["uri"] != uri);
        let edit = edit.save().to_string();
        // Kotlin's seeds are signed.
        let entry = json!({"uri": uri, "title": title, "seed": seed as i64, "edit": edit});
        self.entries.insert(0, entry);
        self.entries.truncate(LIMIT);
        self.write()
    }

    pub fn remove(&mut self, uri: &str) -> Result<(), String> {
        self.entries.retain(|entry| entry["uri"] != uri);
        self.write()
    }

    /// The addresses of the photos, the latest edit first.
    pub fn uris(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter_map(|entry| entry["uri"].as_str())
    }

    /// Everything removed from these photos, unless an edit cannot be read.
    pub fn retouches(&self) -> Option<Vec<Retouch>> {
        let mut retouches = Vec::new();
        for uri in self.uris() {
            retouches.extend(self.find(uri)?.1.retouches);
        }
        Some(retouches)
    }

    fn write(&self) -> Result<(), String> {
        // Replace the file in one step, so that a crash cannot leave half of it.
        let partial = self.path.with_extension("partial");
        std::fs::write(&partial, Value::from(self.entries.clone()).to_string())
            .and_then(|()| std::fs::rename(&partial, &self.path))
            .map_err(|error| format!("Could not save the edit: {error}"))
    }
}

/// Text out of XML.
fn plain(xml: &str) -> String {
    let mut parts = xml.split('&');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let Some((entity, rest)) = part.split_once(';') else {
            text.push('&');
            text.push_str(part);
            continue;
        };
        let number = entity.strip_prefix('#').and_then(|number| {
            let number = match number.strip_prefix('x') {
                Some(number) => u32::from_str_radix(number, 16),
                None => number.parse(),
            };
            char::from_u32(number.ok()?)
        });
        text.extend(match entity {
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            _ => number,
        });
        text.push_str(rest);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Tool;

    #[test]
    fn edits_move_over_from_the_kotlin_app() {
        let folder = std::env::temp_dir().join(format!("grainlegit-old-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = folder.join("last-edit.xml");
        let edit = Edit::default().with(Tool::Exposure, 0.7);
        let entries = json!([{
            "uri": "a", "title": "Tom & \"Jo\" <3\n", "seed": -5, "edit": edit.save().to_string(),
        }]);
        let xml = entries
            .to_string()
            .replace('&', "&amp;")
            .replace('"', "&quot;");
        let xml = xml.replace('<', "&lt;");
        let xml = format!("<map>\n<string name=\"recent-edits\">{xml}</string>\n</map>");
        std::fs::write(&old, xml).unwrap();
        let path = folder.join("recent-edits.json");
        let mut saved = Saved::open(path.clone());
        saved.import(&old).unwrap();
        assert_eq!(saved.find("a"), Some((-5_i64 as u64, edit.clone())));
        assert_eq!(saved.entries[0]["title"], "Tom & \"Jo\" <3\n");
        // Only once: these are now the edits.
        saved.remove("a").unwrap();
        let mut saved = Saved::open(path);
        saved.import(&old).unwrap();
        assert!(saved.find("a").is_none());
        assert_eq!(plain("a&#65;&#x42;&apos;&"), "aAB'&");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn edits_survive_a_restart() {
        let path = std::env::temp_dir().join(format!("grainlegit-{}.json", std::process::id()));
        let edit = Edit::default().with(Tool::Exposure, 0.7);
        let mut saved = Saved::open(path.clone());
        assert!(saved.find("a").is_none());
        saved.store("a", "A", u64::MAX - 5, &edit).unwrap();
        saved.store("b", "B", 1, &Edit::default()).unwrap();
        let found = Saved::open(path.clone()).find("a");
        assert_eq!(found, Some((u64::MAX - 5, edit)));
        assert_eq!(saved.uris().collect::<Vec<_>>(), ["b", "a"]);
        saved.remove("b").unwrap();
        assert!(Saved::open(path.clone()).find("b").is_none());
        std::fs::remove_file(path).unwrap();
    }
}
