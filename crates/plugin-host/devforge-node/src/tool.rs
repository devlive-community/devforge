//! A tool a project brings: whether the user lets it run, with the notices that ask and tell.
//! The plugin has the messages `tool.ask` (`{project}`), `tool.allow`, `tool.never`, and where
//! it tells of them `tool.failed` (`{reason}`) and `tool.missing`; and a setting to turn the
//! tool off, on by default.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_process_sdk::{
    Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, SERVICE_NOTE, SETTINGS_CHANGED,
};
use serde_json::Value;

use crate::consent::{ALLOW, Change, Consent, NEVER, NOTICE};
use crate::node::another;
use crate::worker::lock;

/// What an event means for the tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    Nothing,
    /// It may run where it did not before.
    On,
    /// It is turned off: what runs of it ends.
    Off,
    /// The project uses another Node.js: what runs starts anew.
    Runtime(PathBuf),
}

#[derive(Debug)]
pub struct Tool {
    /// The setting that turns it off.
    setting: &'static str,
    consent: Mutex<Consent>,
}

fn show(host: &Host, changes: Vec<Change>) {
    for change in changes {
        let told = match change {
            Change::Show(window, notice) => host.notice(&window, notice),
            Change::Clear(window, id) => host.clear_notice(&window, id),
        };
        if let Err(error) = told {
            eprintln!("a window was not told: {error}");
        }
    }
}

impl Tool {
    /// The tool that `setting` turns off, with the answers kept in `data`.
    pub fn new(setting: &'static str, data: Option<&Path>) -> Self {
        Self {
            setting,
            consent: Mutex::new(Consent::load(data)),
        }
    }

    /// Whether it is not turned off.
    pub fn is_on(&self, host: &Host) -> bool {
        !matches!(host.setting(self.setting), Ok(Some(Value::Bool(false))))
    }

    /// Whether it may run in `project`; asks the user when that is not known.
    pub fn may_run(&self, host: &Host, project: &Path) -> bool {
        if !self.is_on(host) {
            return false;
        }
        let (allowed, changes) = lock(&self.consent).ask(project);
        show(host, changes);
        allowed
    }

    /// Whether the user has yet to answer for `project`.
    pub fn is_asking(&self, project: &Path) -> bool {
        lock(&self.consent).asking(project)
    }

    /// The project shown in a window that `file` is in.
    pub fn project_of(&self, file: &Path) -> Option<PathBuf> {
        lock(&self.consent).project_of(file)
    }

    /// Tells the windows of `project` what it lacks for the tool.
    pub fn is_missing(&self, host: &Host, project: &Path) {
        let changes = lock(&self.consent).missing(project);
        show(host, changes);
    }

    /// It worked in `project`, or failed for `reason`, which is told once.
    pub fn outcome(&self, host: &Host, project: &Path, reason: Option<&str>) {
        let changes = lock(&self.consent).outcome(project, reason);
        show(host, changes);
    }

    /// Takes an event of the plugin.
    pub fn event(&self, host: &Host, topic: &str, event: &Value) -> Meaning {
        let text = |key: &str| event[key].as_str().unwrap_or_default();
        let (window, asked) = (text("window"), text("id") == NOTICE);
        let mut meaning = Meaning::Nothing;
        let changes = match topic {
            SERVICE_NOTE => {
                return another(event).map_or(Meaning::Nothing, Meaning::Runtime);
            }
            PROJECT_OPENED => lock(&self.consent).opened(window, Path::new(text("project"))),
            NOTICE_DISMISSED if asked => lock(&self.consent).close(window),
            NOTICE_ACTION if asked && text("action") == ALLOW => {
                meaning = Meaning::On;
                lock(&self.consent).allow(window)
            }
            NOTICE_ACTION if asked && text("action") == NEVER => {
                if let Err(error) = host.set_setting(self.setting, Value::Bool(false)) {
                    eprintln!("the tool was not turned off: {error}");
                }
                lock(&self.consent).close(window)
            }
            SETTINGS_CHANGED
                if event["keys"]
                    .as_array()
                    .is_some_and(|keys| keys.iter().any(|key| key == self.setting)) =>
            {
                if self.is_on(host) {
                    meaning = Meaning::On;
                    Vec::new()
                } else {
                    meaning = Meaning::Off;
                    lock(&self.consent).forget()
                }
            }
            _ => return meaning,
        };
        show(host, changes);
        meaning
    }
}
