//! The user's keymap: the actions they bound to other keys, kept in `keymap.json` next to the
//! settings as `{ "action id": ["Ctrl+Alt+S", …] }`. An empty list unbinds an action; an action
//! not listed keeps its defaults. Bindings of actions that are not loaded now (a disabled
//! plugin) are kept for when they come back.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use devforge_base::{Error, Result};
use devforge_core::{KeyOs, KeySequence};

use crate::sessions::lock;

#[derive(Debug, Default)]
pub struct UserKeymap {
    file: Mutex<Option<PathBuf>>,
    bindings: Mutex<BTreeMap<String, Vec<String>>>,
}

impl UserKeymap {
    /// Reads the user's keymap from `file` and keeps it there from now on. A missing file is
    /// an empty keymap; an unreadable one is `keymap.file.invalid` (`path`) and is left alone.
    pub fn load(&self, file: PathBuf) -> Result<()> {
        let read = match std::fs::read_to_string(&file) {
            Ok(text) => {
                serde_json::from_str::<BTreeMap<String, Vec<String>>>(&text).map_err(|_| {
                    Error::new("keymap.file.invalid").with("path", file.display().to_string())
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => {
                Err(Error::new("keymap.file.invalid").with("path", file.display().to_string()))
            }
        };
        let outcome = read.map(|bindings| *lock(&self.bindings) = bindings);
        // Even an unreadable file is not overwritten by mistake: saving needs a good load.
        if outcome.is_ok() {
            *lock(&self.file) = Some(file);
        }
        outcome
    }

    /// The user's bindings, parsed; ones that no longer parse are left out.
    pub fn parsed(&self, os: KeyOs) -> BTreeMap<String, Vec<KeySequence>> {
        lock(&self.bindings)
            .iter()
            .map(|(action, keys)| {
                let sequences = keys
                    .iter()
                    .filter_map(|key| KeySequence::parse(key, os).ok())
                    .collect();
                (action.clone(), sequences)
            })
            .collect()
    }

    /// Binds `action` to `keys` (`None` returns it to its defaults) and saves.
    pub fn set(&self, action: &str, keys: Option<Vec<String>>) -> Result<()> {
        {
            let mut bindings = lock(&self.bindings);
            match keys {
                Some(keys) => bindings.insert(action.to_string(), keys),
                None => bindings.remove(action),
            };
        }
        self.save()
    }

    /// The user's bindings as kept: action id to key texts.
    pub fn bindings(&self) -> BTreeMap<String, Vec<String>> {
        lock(&self.bindings).clone()
    }

    /// Replaces every binding with `bindings` and saves.
    pub fn replace(&self, bindings: BTreeMap<String, Vec<String>>) -> Result<()> {
        *lock(&self.bindings) = bindings;
        self.save()
    }

    /// Returns every action to its defaults and saves.
    pub fn clear(&self) -> Result<()> {
        lock(&self.bindings).clear();
        self.save()
    }

    fn save(&self) -> Result<()> {
        let Some(file) = lock(&self.file).clone() else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&*lock(&self.bindings))
            .map_err(|_| Error::new("keymap.file.unwritable"))?;
        let failed =
            |_| Error::new("keymap.file.unwritable").with("path", file.display().to_string());
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        // Written next to the file and moved over it, so a crash never leaves half a file.
        let temporary = file.with_extension("json.tmp");
        std::fs::write(&temporary, format!("{text}\n")).map_err(failed)?;
        std::fs::rename(&temporary, &file).map_err(failed)
    }
}
