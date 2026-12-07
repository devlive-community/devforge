//! The core side of a desktop session. The core runs in this process (InProc transport);
//! its services are added to the router as the shell grows.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::Result;
use devforge_protocol::{Endpoint, Router, Session};
use serde::Serialize;
use serde_json::Value;

use crate::i18n::Translations;
use crate::workbench::Workbench;

/// What `app/info` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub os: String,
    pub arch: String,
}

impl AppInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        }
    }
}

static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// The services every session shares.
#[derive(Debug)]
pub struct Core {
    translations: Arc<Translations>,
    workbench: Arc<Workbench>,
}

impl Core {
    pub fn new(translations: Translations, workbench: Workbench) -> Self {
        Self {
            translations: Arc::new(translations),
            workbench: Arc::new(workbench),
        }
    }

    pub fn translations(&self) -> &Translations {
        &self.translations
    }

    pub fn workbench(&self) -> &Workbench {
        &self.workbench
    }

    /// A new session and the methods it serves; `endpoint` is the core's end of it, for
    /// what the core sends unasked.
    pub fn session(&self, endpoint: &Endpoint) -> (Session, Router) {
        let id = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let session = Session::new(
            &format!("desktop-{id}"),
            env!("CARGO_PKG_VERSION"),
            Vec::<String>::new(),
        );
        self.translations.listen(endpoint.clone());
        self.workbench.listen(endpoint.clone());
        (
            session,
            self.router()
                .expect("the built-in methods are valid and distinct"),
        )
    }

    fn router(&self) -> Result<Router> {
        let mut router = Router::new();
        router.request("app/info", |_params, _context| {
            Ok(serde_json::to_value(AppInfo::current()).unwrap_or(Value::Null))
        })?;
        self.translations.serve(&mut router)?;
        self.workbench.serve(&mut router)?;
        Ok(router)
    }
}

#[cfg(test)]
#[path = "core_test.rs"]
mod tests;
