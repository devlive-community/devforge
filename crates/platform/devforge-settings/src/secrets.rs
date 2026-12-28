//! Secrets (tokens, passwords, license leases) never live in settings files or SQLite. They go
//! to the operating system's credential store: Keychain on macOS, Credential Manager on Windows
//! and the Secret Service (GNOME Keyring, KWallet) on Linux.
//!
//! Keys are namespaced by plugin, so a plugin can only reach its own secrets through the
//! plugin API, and uninstalling a plugin can remove them all.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use devforge_base::{Error, PluginId, Result};
#[cfg(all(unix, not(target_os = "macos")))]
use keyring_core as keyring;

/// Service name under which all entries are stored in the OS credential store.
const SERVICE: &str = "org.devlive.devforge";

/// The address of one secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SecretKey {
    pub plugin: PluginId,
    /// Plugin-chosen name, e.g. `repository:central` or `account`.
    pub name: String,
}

impl SecretKey {
    pub fn new(plugin: &PluginId, name: &str) -> Result<Self> {
        if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
            return Err(Error::new("secrets.key.invalid").with("name", name));
        }
        Ok(Self {
            plugin: plugin.clone(),
            name: name.to_string(),
        })
    }

    /// The account name used in the OS store.
    pub fn account(&self) -> String {
        format!("{}/{}", self.plugin, self.name)
    }
}

/// A credential store. Values never appear in logs or errors.
pub trait SecretStore: Send + Sync + fmt::Debug {
    fn get(&self, key: &SecretKey) -> Result<Option<String>>;
    fn set(&self, key: &SecretKey, value: &str) -> Result<()>;
    /// Removing a missing secret is not an error.
    fn delete(&self, key: &SecretKey) -> Result<()>;
}

/// The OS credential store.
#[derive(Debug, Default)]
pub struct KeyringSecretStore;

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &SecretKey) -> Result<keyring::Entry> {
        open(&key.account()).map_err(|err| keyring_error(key, &err))
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn open(account: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, account)
}

/// Connects each time: the service may have been started again since. No collection is named, so
/// an entry is found in whichever one it was saved.
#[cfg(all(unix, not(target_os = "macos")))]
fn open(account: &str) -> keyring::Result<keyring::Entry> {
    use keyring::api::CredentialStoreApi as _;
    zbus_secret_service_keyring_store::Store::new()?.build(SERVICE, account, None)
}

fn keyring_error(key: &SecretKey, error: &keyring::Error) -> Error {
    let code = match error {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            "secrets.store.unavailable"
        }
        keyring::Error::TooLong(..) | keyring::Error::Invalid(..) => "secrets.key.invalid",
        _ => "secrets.store.failed",
    };
    // Only the key goes into the error, never the value.
    Error::new(code)
        .with("key", key.account())
        .with("reason", error.to_string())
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>> {
        match Self::entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keyring_error(key, &error)),
        }
    }

    fn set(&self, key: &SecretKey, value: &str) -> Result<()> {
        Self::entry(key)?
            .set_password(value)
            .map_err(|err| keyring_error(key, &err))
    }

    fn delete(&self, key: &SecretKey) -> Result<()> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keyring_error(key, &error)),
        }
    }
}

/// An in-memory store for tests, headless runs and machines without a credential service.
#[derive(Default)]
pub struct MemorySecretStore {
    values: Mutex<BTreeMap<SecretKey, String>>,
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Keys only: values must not leak into debug output.
        f.debug_struct("MemorySecretStore")
            .field(
                "keys",
                &self
                    .lock()
                    .keys()
                    .map(SecretKey::account)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<SecretKey, String>> {
        self.values.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &SecretKey) -> Result<Option<String>> {
        Ok(self.lock().get(key).cloned())
    }

    fn set(&self, key: &SecretKey, value: &str) -> Result<()> {
        self.lock().insert(key.clone(), value.to_string());
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<()> {
        self.lock().remove(key);
        Ok(())
    }
}

#[cfg(test)]
#[path = "secrets_test.rs"]
mod tests;
