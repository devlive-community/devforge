//! Starting a language server that has to be got first.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, NOTICE_ACTION, TASK_RETRY};
use serde_json::{Value, json};

/// The button of the notice about a missing server.
const DOWNLOAD: &str = "download";

#[derive(Debug, Default)]
struct State {
    /// Every project the server was asked for.
    projects: BTreeSet<PathBuf>,
    /// Those that wait for it.
    waiting: BTreeSet<PathBuf>,
    /// Whether it is being got.
    busy: bool,
    /// Whether the user, or their settings, did not want it.
    refused: bool,
    /// Whether the user asked for it just now.
    wanted: bool,
    /// Why it could not be got, for the projects not told yet.
    failed: Option<(Error, BTreeSet<PathBuf>)>,
}

/// A language server the plugin gets when it is not there.
#[derive(Debug, Clone)]
pub struct Servers {
    /// Its id in the manifest.
    server: &'static str,
    /// The text that says what is missing, by key, once the user did not want it.
    missing: &'static str,
    state: Arc<Mutex<State>>,
}

impl Servers {
    pub fn new(server: &'static str, missing: &'static str) -> Self {
        Self {
            server,
            missing,
            state: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that `project` uses the server, whose start is asked for again when it changes.
    pub fn used(&self, project: &Path) {
        self.lock().projects.insert(project.to_path_buf());
    }

    /// The answer to `launch` for `project` while the server is not there: `get` gets it, told
    /// whether the user asked for it just now, and the server is started once it did.
    pub fn launch(
        &self,
        host: &Host,
        project: &Path,
        get: impl FnOnce(&Host, bool) -> Result<()> + Send + 'static,
    ) -> Result<Value> {
        let mut state = self.lock();
        state.projects.insert(project.to_path_buf());
        if state.refused {
            return Ok(json!({ "missing": self.missing,
                "action": { "id": DOWNLOAD, "label": "missing.download" } }));
        }
        if let Some((error, projects)) = &mut state.failed
            && projects.remove(project)
        {
            return Err(error.clone());
        }
        state.waiting.insert(project.to_path_buf());
        if !state.busy {
            let wanted = std::mem::take(&mut state.wanted);
            let (this, host) = (self.clone(), host.clone());
            std::thread::Builder::new()
                .name("get-server".into())
                .spawn(move || this.got(&host, get(&host, wanted)))
                .map_err(|e| Error::new("process.spawn-failed").with("reason", e.to_string()))?;
            state.busy = true;
        }
        Ok(json!({ "waiting": true }))
    }

    /// Has each waiting project ask again how to start: it now hears how, or why it cannot be.
    fn got(&self, host: &Host, outcome: Result<()>) {
        let waiting = {
            let mut state = self.lock();
            state.busy = false;
            let waiting = std::mem::take(&mut state.waiting);
            match outcome {
                Err(error) if crate::refused(&error) => state.refused = true,
                Err(error) => state.failed = Some((error, waiting.clone())),
                Ok(()) => state.failed = None,
            }
            waiting
        };
        self.start(host, waiting);
    }

    fn start(&self, host: &Host, projects: BTreeSet<PathBuf>) {
        for project in projects {
            let args = json!({ "project": project, "server": self.server });
            if let Err(error) = host.request("language/start", args) {
                eprintln!("{}: {error}", self.server);
            }
        }
    }

    /// Something changed, such as a setting: every project asks again.
    pub fn restart(&self, host: &Host) {
        let projects = {
            let mut state = self.lock();
            (state.refused, state.failed) = (false, None);
            state.projects.clone()
        };
        self.start(host, projects);
    }

    /// Takes the events about it: the notice's button, and `task` started again. Whether it was
    /// one of them.
    pub fn event(&self, host: &Host, topic: &str, event: &Value, task: &str) -> bool {
        let asked = match topic {
            NOTICE_ACTION => {
                event["action"] == DOWNLOAD
                    && event["id"] == format!("missing-server:{}", self.server)
            }
            TASK_RETRY => event["key"] == task,
            _ => false,
        };
        if asked {
            self.lock().wanted = true;
            self.restart(host);
        }
        asked
    }
}
