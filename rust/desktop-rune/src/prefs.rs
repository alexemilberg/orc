//! What the app remembers between runs: `<orc home>/rune/prefs.json`, never an OS app-data folder.
//! Keys are the Electron app's localStorage names (`orc.sidebar-open`).
#![allow(dead_code, reason = "read and written by the features")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// `ORC_HOME`, else the installed orc's `~/.orc`, or `~/.orc/dev` for a debug build.
pub fn orc_home() -> PathBuf {
    if let Some(home) = std::env::var_os("ORC_HOME").filter(|h| !h.is_empty()) {
        return home.into();
    }
    let base = std::env::home_dir().unwrap_or_default().join(".orc");
    if cfg!(debug_assertions) { base.join("dev") } else { base }
}

/// The app's own folder in there: settings, icons, downloads.
pub fn app_dir() -> PathBuf {
    orc_home().join("rune")
}

/// The whole file, and what to do when it cannot be written.
type Write = (String, Option<Box<dyn FnOnce() + Send>>);

pub struct Prefs {
    values: BTreeMap<String, Value>,
    /// To the thread that writes; it takes the newest and skips the rest. None keeps them in memory only.
    writer: Option<mpsc::Sender<Write>>,
}

impl Prefs {
    pub fn open() -> Self {
        Self::open_at(app_dir().join("prefs.json"))
    }

    pub fn memory() -> Self {
        Self { values: BTreeMap::new(), writer: None }
    }

    fn open_at(path: PathBuf) -> Self {
        let values = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let (writer, changes) = mpsc::channel::<Write>();
        std::thread::spawn(move || {
            while let Ok((mut newest, failed)) = changes.recv() {
                let mut failed = vec![failed];
                for (text, f) in changes.try_iter() {
                    newest = text;
                    failed.push(f);
                }
                if let Err(e) = write_atomic(&path, newest.as_bytes()) {
                    eprintln!("cannot save {}: {e}", path.display());
                    failed.into_iter().flatten().for_each(|f| f());
                }
            }
        });
        Self { values, writer: Some(writer) }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.values.get(key).and_then(|v| T::deserialize(v).ok())
    }

    pub fn set(&mut self, key: &str, value: impl Serialize) {
        self.write(key, value, None);
    }

    /// `set`, which calls `failed` when the file cannot be written.
    pub fn set_or(&mut self, key: &str, value: impl Serialize, failed: impl FnOnce() + Send + 'static) {
        self.write(key, value, Some(Box::new(failed)));
    }

    fn write(&mut self, key: &str, value: impl Serialize, failed: Option<Box<dyn FnOnce() + Send>>) {
        let Ok(value) = serde_json::to_value(value) else { return };
        if self.values.get(key) == Some(&value) {
            return;
        }
        self.values.insert(key.to_owned(), value);
        if let Some(writer) = &self.writer
            && let Ok(text) = serde_json::to_string_pretty(&self.values)
        {
            writer.send((text, failed)).ok();
        }
    }
}

/// Writes beside the file, then puts it in place, so a crash never leaves half of it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_of_another_shape_reads_as_none() {
        let mut p = Prefs::memory();
        p.set("orc.sidebar-width", 280);
        assert_eq!(p.get::<f32>("orc.sidebar-width"), Some(280.0));
        assert_eq!(p.get::<bool>("orc.sidebar-width"), None);
        assert_eq!(p.get::<bool>("absent"), None);
    }

    #[test]
    fn a_failed_write_is_told() {
        // A file where the folder should be.
        let mut p = Prefs::open_at(std::env::current_exe().unwrap().join("prefs.json"));
        let (tell, told) = mpsc::channel();
        p.set_or("orc.close-action", "quit", move || tell.send(()).unwrap());
        told.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }
}
