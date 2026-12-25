//! The same settings and shortcuts on several computers, through a folder the user chooses:
//! one that a cloud drive, a file server or Git carries between them. DevForge has no server
//! for this and sends nothing anywhere itself.
//!
//! Every computer writes only its own file, `devforge-settings/<id>.json` in that folder, so
//! two never write the same one. It holds each value with the time it was changed; the newest
//! of all files is what every computer takes (`null` returns a setting to its default):
//!
//! ```json
//! { "schema": 1, "settings": { "editor.fontSize": { "value": 14, "at": 1798160000000 } },
//!   "keymap": { "platform.find": { "value": ["Ctrl+Alt+F"], "at": 1798160000000 } } }
//! ```
//!
//! What a computer had before it joined has no time, and gives way to what is in the folder.
//! Only values that suit every computer and hold no secret are shared, see [`shared`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::menus::Menus;
use crate::projects::Shell;
use crate::sessions::{lock, to_value};
use crate::settings::SettingsService;

const NAMESPACE: &str = "settings-sync";
const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE settings_sync (
              name TEXT PRIMARY KEY NOT NULL,
              value TEXT NOT NULL
          );",
}];
/// The folder made in the one the user chooses.
const FOLDER: &str = "devforge-settings";
const SCHEMA: u32 = 1;
/// How often the folder and the settings are compared.
const PAUSE: Duration = Duration::from_secs(5);
/// Larger files are not read: they are none of ours.
const LARGEST: u64 = 4 << 20;
/// The platform's settings that are shared. The others are about one computer (its network),
/// are a consent, or decide what may run on it.
const SECTIONS: &[&str] = &["appearance", "editor", "templates", "system"];

/// A value and when it was changed, in milliseconds; 0 when that is not known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    value: Value,
    at: u64,
}

type Entries = BTreeMap<String, Entry>;

/// What a computer's file holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Shared {
    schema: u32,
    #[serde(default)]
    settings: Entries,
    #[serde(default)]
    keymap: Entries,
}

/// This computer's part.
#[derive(Debug, Clone)]
struct Joined {
    folder: PathBuf,
    /// Its file's name, without the ending.
    id: String,
    own: Shared,
    /// Whether the file has all of `own`.
    written: bool,
    /// Whether nothing was compared yet since the IDE started.
    first: bool,
}

#[derive(Debug, Default)]
struct State {
    joined: Option<Joined>,
    /// When all files were last compared, in milliseconds.
    at: Option<u64>,
    error: Option<Error>,
    /// The other computers' files.
    others: usize,
}

/// What `settingsSync/state` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncView {
    pub folder: Option<String>,
    pub others: usize,
    pub at: Option<u64>,
    pub error: Option<Value>,
}

pub struct SettingsSync {
    store: Arc<Store>,
    settings: Arc<SettingsService>,
    menus: Arc<Menus>,
    shell: OnceLock<Arc<dyn Shell>>,
    state: Mutex<State>,
}

impl std::fmt::Debug for SettingsSync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsSync").finish_non_exhaustive()
    }
}

/// Whether the setting `key` declared with `schema` is shared.
///
/// Of plugins' settings only switches, numbers and choices are, and those declared with
/// `x-sync = true`: any other text may be a password or a path of this computer.
fn shared(platform: bool, key: &str, schema: &Value) -> bool {
    if platform {
        let section = key.split('.').next().unwrap_or_default();
        return SECTIONS.contains(&section);
    }
    match schema["x-sync"].as_bool() {
        Some(sync) => sync,
        None => {
            matches!(
                schema["type"].as_str(),
                Some("boolean" | "integer" | "number")
            ) || schema["enum"].is_array()
                || schema["oneOf"].is_array()
        }
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(since.unwrap_or_default().as_millis()).unwrap_or(u64::MAX)
}

/// Notes in `own` what changed: `values` are those now, a missing one is at its default;
/// keys that `known` does not know are left alone. Whether something did.
fn note(
    own: &mut Entries,
    values: &BTreeMap<String, Value>,
    known: impl Fn(&str) -> bool,
    at: u64,
) -> bool {
    let mut changed = false;
    for (key, value) in values.iter().filter(|(key, _)| known(key)) {
        if own.get(key).is_none_or(|entry| &entry.value != value) {
            let value = value.clone();
            own.insert(key.clone(), Entry { value, at });
            changed = true;
        }
    }
    for (key, entry) in own.iter_mut() {
        if !entry.value.is_null() && !values.contains_key(key) && known(key) {
            *entry = Entry {
                value: Value::Null,
                at,
            };
            changed = true;
        }
    }
    changed
}

/// The entries of `others` that are newer than those of `own`. Of two as new the greater value
/// is taken, so that every computer takes the same.
fn newer(own: &Entries, others: &[&Entries]) -> Entries {
    let mut found = Entries::new();
    let rank = |entry: &Entry| (entry.at, entry.value.to_string());
    for (key, entry) in others.iter().flat_map(|entries| entries.iter()) {
        let best = found.get(key).or_else(|| own.get(key));
        if best.is_none_or(|best| rank(entry) > rank(best)) {
            found.insert(key.clone(), entry.clone());
        }
    }
    found
}

fn io(path: &Path, error: &std::io::Error) -> Error {
    Error::new("settings.sync.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The files of the other computers in `folder`. One that cannot be read, half carried over or
/// of a newer DevForge, is left out until it can.
fn read_others(folder: &Path, id: &str) -> Result<Vec<Shared>> {
    let entries = std::fs::read_dir(folder).map_err(|e| io(folder, &e))?;
    let mut others = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| io(folder, &e))?.path();
        let is_other = path.extension().is_some_and(|ending| ending == "json")
            && path.file_stem().is_some_and(|name| name != id);
        let small = || std::fs::metadata(&path).is_ok_and(|data| data.len() <= LARGEST);
        if !is_other || !small() {
            continue;
        }
        let shared = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Shared>(&bytes).ok());
        match shared {
            Some(shared) if shared.schema == SCHEMA => others.push(shared),
            _ => tracing::warn!(path = %path.display(), "a settings file is not understood"),
        }
    }
    Ok(others)
}

fn write(folder: &Path, id: &str, own: &Shared) -> Result<()> {
    let text = serde_json::to_string_pretty(own)
        .map_err(|e| Error::new("settings.sync.io").with("reason", e.to_string()))?;
    let file = folder.join(format!("{id}.json"));
    // Written next to the file and moved over it: nobody reads half of it.
    let temporary = folder.join(format!("{id}.tmp"));
    std::fs::write(&temporary, format!("{text}\n"))
        .and_then(|()| std::fs::rename(&temporary, &file))
        .map_err(|e| io(&file, &e))
}

impl SettingsSync {
    pub fn new(
        store: Arc<Store>,
        settings: Arc<SettingsService>,
        menus: Arc<Menus>,
    ) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        let this = Self {
            store,
            settings,
            menus,
            shell: OnceLock::new(),
            state: Mutex::default(),
        };
        if let Some(folder) = this.stored("folder")? {
            let own = this.stored("own")?;
            let own = own.and_then(|own| serde_json::from_str(&own).ok());
            lock(&this.state).joined = Some(Joined {
                folder: folder.into(),
                id: this.id()?,
                own: own.unwrap_or_else(Self::nothing),
                written: false,
                first: true,
            });
        }
        Ok(this)
    }

    fn nothing() -> Shared {
        Shared {
            schema: SCHEMA,
            ..Shared::default()
        }
    }

    pub fn set_shell(&self, shell: Arc<dyn Shell>) {
        let _ = self.shell.set(shell);
    }

    fn stored(&self, name: &str) -> Result<Option<String>> {
        self.store.with(|db| {
            db.query_row(
                "SELECT value FROM settings_sync WHERE name = ?1",
                params![name],
                |row| row.get(0),
            )
            .map(Some)
            .or_else(|error| match error {
                devforge_store::rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|e| sql_error(&e))
        })
    }

    fn keep(&self, name: &str, value: &str) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "INSERT INTO settings_sync (name, value) VALUES (?1, ?2)
                 ON CONFLICT(name) DO UPDATE SET value = ?2",
                params![name, value],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    /// What this computer's file is called: chance, so that it tells nothing about it.
    fn id(&self) -> Result<String> {
        if let Some(id) = self.stored("id")? {
            return Ok(id);
        }
        let id = self.store.with(|db| {
            db.query_row("SELECT lower(hex(randomblob(8)))", [], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| sql_error(&e))
        })?;
        self.keep("id", &id)?;
        Ok(id)
    }

    /// Whether the setting `key` is shared; not when no plugin declares it now, as its kind is
    /// not known then.
    fn shares(&self, key: &str) -> bool {
        self.settings.property(key).is_some_and(|(plugin, found)| {
            shared(plugin.as_str() == crate::i18n::PLATFORM, key, &found.schema)
        })
    }

    /// Shares the settings through `folder` from now on.
    pub fn join(&self, folder: &Path) -> Result<()> {
        // Its own folder chosen, as on another computer.
        let folder = if folder.file_name().is_some_and(|name| name == FOLDER) {
            folder.to_path_buf()
        } else {
            folder.join(FOLDER)
        };
        std::fs::create_dir_all(&folder).map_err(|e| io(&folder, &e))?;
        let mut own = Self::nothing();
        note(
            &mut own.settings,
            &self.settings.user_values(),
            |key| self.shares(key),
            0,
        );
        note(&mut own.keymap, &self.bindings(), |_| true, 0);
        self.keep("folder", &folder.display().to_string())?;
        *lock(&self.state) = State {
            joined: Some(Joined {
                folder,
                id: self.id()?,
                own,
                written: false,
                first: false,
            }),
            ..State::default()
        };
        self.sync();
        Ok(())
    }

    /// Shares nothing any more. The settings stay as they are, and so do the files.
    pub fn leave(&self) -> Result<()> {
        *lock(&self.state) = State::default();
        self.store.with(|db| {
            db.execute("DELETE FROM settings_sync WHERE name <> 'id'", [])
                .map(drop)
                .map_err(|e| sql_error(&e))
        })
    }

    fn bindings(&self) -> BTreeMap<String, Value> {
        let bindings = self.menus.user_bindings();
        bindings
            .into_iter()
            .map(|(action, keys)| (action, json!(keys)))
            .collect()
    }

    /// Takes what changed on other computers, and tells them what changed here.
    pub fn sync(&self) {
        let mut state = lock(&self.state);
        let Some(joined) = &mut state.joined else {
            return;
        };
        match self.compare(joined) {
            Ok(others) => {
                state.others = others;
                state.at = Some(now());
                state.error = None;
            }
            Err(error) => {
                // The drive may be away for a while: told once.
                if state.error.is_none() {
                    tracing::warn!(code = error.code(), %error, "settings are not shared");
                }
                state.error = Some(error);
            }
        }
    }

    /// Settings that are all gone since the IDE last ran were lost with their file, which is
    /// damaged or was deleted, and are no wish to return every computer to the defaults.
    fn restore(&self, own: &Shared) -> Result<()> {
        let kept = |entries: &Entries| -> BTreeMap<String, Value> {
            let there = entries.iter().filter(|(_, entry)| !entry.value.is_null());
            there
                .map(|(key, entry)| (key.clone(), entry.value.clone()))
                .collect()
        };
        if self.settings.user_values().is_empty() {
            self.settings.import(kept(&own.settings))?;
        }
        if self.menus.user_bindings().is_empty() {
            let bindings = kept(&own.keymap)
                .into_iter()
                .filter_map(|(action, keys)| Some((action, serde_json::from_value(keys).ok()?)))
                .collect::<BTreeMap<String, Vec<String>>>();
            if !bindings.is_empty() {
                self.menus.replace_bindings(bindings)?;
            }
        }
        Ok(())
    }

    fn compare(&self, joined: &mut Joined) -> Result<usize> {
        let before = joined.own.clone();
        let own = &mut joined.own;
        let at = now();
        if std::mem::take(&mut joined.first) {
            self.restore(own)?;
        }
        note(
            &mut own.settings,
            &self.settings.user_values(),
            |key| self.shares(key),
            at,
        );
        note(&mut own.keymap, &self.bindings(), |_| true, at);

        // Written later when the folder is away now.
        joined.written &= *own == before;

        let others = read_others(&joined.folder, &joined.id)?;
        let theirs: Vec<&Entries> = others.iter().map(|other| &other.settings).collect();
        for (key, entry) in newer(&own.settings, &theirs) {
            // What this computer has no use for, or refuses, the others still have.
            if self.shares(&key) && self.settings.set(&key, entry.value.clone()).is_ok() {
                own.settings.insert(key, entry);
            }
        }
        let theirs: Vec<&Entries> = others.iter().map(|other| &other.keymap).collect();
        let taken = newer(&own.keymap, &theirs);
        if !taken.is_empty() {
            let mut bindings = self.menus.user_bindings();
            for (action, entry) in &taken {
                match serde_json::from_value::<Vec<String>>(entry.value.clone()) {
                    Ok(keys) => bindings.insert(action.clone(), keys),
                    Err(_) => bindings.remove(action),
                };
            }
            if bindings != self.menus.user_bindings() {
                self.menus.replace_bindings(bindings)?;
            }
            own.keymap.extend(taken);
        }

        // What it had when it joined and nobody else has is as good as changed now.
        for entry in own.settings.values_mut().chain(own.keymap.values_mut()) {
            if entry.at == 0 {
                entry.at = at;
            }
        }

        if *own != before || !joined.written {
            joined.written = false;
            let text = serde_json::to_string(own)
                .map_err(|e| Error::new("settings.sync.io").with("reason", e.to_string()))?;
            self.keep("own", &text)?;
            write(&joined.folder, &joined.id, own)?;
            joined.written = true;
        }
        Ok(others.len())
    }

    /// Compares again and again, as long as this is there.
    pub fn watch(self: &Arc<Self>) -> Result<()> {
        let this: Weak<Self> = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("settings-sync".into())
            .spawn(move || {
                while let Some(this) = this.upgrade() {
                    this.sync();
                    drop(this);
                    std::thread::sleep(PAUSE);
                }
            })
            .map(drop)
            .map_err(|e| Error::new("settings.sync.io").with("reason", e.to_string()))
    }

    pub fn view(&self) -> SyncView {
        let state = lock(&self.state);
        SyncView {
            folder: state
                .joined
                .as_ref()
                .map(|joined| joined.folder.display().to_string()),
            others: state.others,
            at: state.at,
            error: state.error.as_ref().map(|e| json!(e)),
        }
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("settingsSync/state", move |_params, _context| {
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("settingsSync/join", move |_params, _context| {
            let shell = this
                .shell
                .get()
                .ok_or_else(|| Error::new("plugins.no-shell"))?;
            if let Some(folder) = shell.pick_folder() {
                this.join(&folder)?;
            }
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("settingsSync/now", move |_params, _context| {
            this.sync();
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("settingsSync/leave", move |_params, _context| {
            this.leave()?;
            to_value(&this.view())
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "settings_sync_test.rs"]
mod tests;
