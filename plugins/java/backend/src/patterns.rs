//! What the Java Patterns window asks, answered from the project's files with the open ones as
//! they are in the editor.

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_java_patterns::files::{self, Texts};
use devforge_process_sdk::{Host, UiCaller};
use serde_json::Value;

struct Edited<'a> {
    host: &'a Host,
    open: Vec<PathBuf>,
}

impl Texts for Edited<'_> {
    fn edited(&self) -> Vec<(PathBuf, String)> {
        let java = self.open.iter().filter(|path| files::is_java(path));
        java.filter_map(|path| Some((path.clone(), self.host.editor_text(path).ok()??)))
            .collect()
    }
}

pub fn answer(host: &Host, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
    let project = caller
        .project
        .as_deref()
        .ok_or_else(|| Error::new("patterns.no-project"))?;
    let texts = Edited {
        host,
        open: host.open_documents().unwrap_or_default(),
    };
    devforge_java_patterns::answer(project, &texts, method, params)
}
