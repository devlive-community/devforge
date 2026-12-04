//! Settings.
//!
//! Every setting key (`<section>.<name>`, e.g. `editor.tabSize`) is declared by a plugin with a
//! JSON Schema. Values come from layers, lowest to highest priority: schema defaults, user
//! settings, project settings and managed policy. Policy values lock their keys. Writes are
//! validated; stored values that no longer validate (after a plugin update) are skipped when
//! resolving, so a bad file never breaks the IDE.

mod schema;
mod secrets;
mod settings;

pub use schema::validate;
pub use secrets::{KeyringSecretStore, MemorySecretStore, SecretKey, SecretStore};
pub use settings::{Inspection, Layer, SETTINGS_CHANGED, Settings, SettingsChanged};
