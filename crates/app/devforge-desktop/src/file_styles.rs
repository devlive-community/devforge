//! How the files of a project are to be written: indentation, line ends and the like.
//!
//! A plugin that reads such rules from files of a project contributes to [`FILE_STYLE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileStyle"]]
//! id = "sample"
//! impl = "style"
//! sources = [".samplestyle"]
//! ```
//!
//! `sources` are the names of the files the rules are in. Where one of them is beside a file or
//! in a folder above it, the core calls `style` with `{path}`, and the plugin answers a
//! [`FileStyle`], each part of it only where a rule says so. The editor indents so, formatters
//! are told (`indentation`), and the rest is done as an edited file is saved. The first plugin
//! that says something about a part is followed.

use std::ops::Range;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Endpoint;
use devforge_vfs::{LineSeparator, TextFormat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::sessions::Listeners;
use crate::structure::Caller;

/// The platform's extension point for the style of files.
pub const FILE_STYLE_POINT: &str = "org.devlive.devforge.platform.fileStyle";
/// The method such a plugin answers.
pub const STYLE: &str = "style";
/// Sent to every session when files may be indented otherwise than before.
pub const CHANGED: &str = "language/indentationChanged";

/// How a file is indented; what is `None` is as the user's settings say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Indentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabs: Option<bool>,
    /// The columns of a level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    /// The columns of a tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_width: Option<u8>,
}

/// What rules say about one file; what is `None` stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileStyle {
    #[serde(flatten)]
    pub indentation: Indentation,
    pub line_separator: Option<LineSeparator>,
    /// The WHATWG name of the encoding.
    pub encoding: Option<String>,
    pub bom: Option<bool>,
    pub trim_trailing_whitespace: Option<bool>,
    /// Whether the text is to end with a line end; `false` leaves it as it is.
    pub final_newline: Option<bool>,
}

impl FileStyle {
    fn or(self, other: Self) -> Self {
        let (own, its) = (self.indentation, other.indentation);
        Self {
            indentation: Indentation {
                tabs: own.tabs.or(its.tabs),
                size: own.size.or(its.size),
                tab_width: own.tab_width.or(its.tab_width),
            },
            line_separator: self.line_separator.or(other.line_separator),
            bom: if self.encoding.is_some() {
                self.bom
            } else {
                self.bom.or(other.bom)
            },
            encoding: self.encoding.or(other.encoding),
            trim_trailing_whitespace: self
                .trim_trailing_whitespace
                .or(other.trim_trailing_whitespace),
            final_newline: self.final_newline.or(other.final_newline),
        }
    }

    /// The edits that make `text` what is to be saved: byte ranges, in order, each with what
    /// replaces it. The line end at the end is one of its own, so that a cursor there stays on
    /// its line.
    pub fn edits(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut edits = Vec::new();
        let mut kept = text.len();
        if self.trim_trailing_whitespace == Some(true) {
            let mut start = 0;
            for line in text.split('\n') {
                let end = start + line.len();
                let trimmed = start + line.trim_end_matches([' ', '\t']).len();
                if trimmed < end {
                    edits.push((trimmed..end, String::new()));
                }
                (start, kept) = (end + 1, trimmed);
            }
        }
        let ends = text[..kept].is_empty() || text[..kept].ends_with('\n');
        if self.final_newline == Some(true) && !ends {
            edits.push((text.len()..text.len(), "\n".into()));
        }
        edits
    }

    /// How a file stored as `format` is to be stored. The encoding changes only from Unicode:
    /// any other one was guessed from the bytes, and a wrong guess would spoil the text.
    pub fn format(&self, format: &TextFormat) -> TextFormat {
        let mut styled = format.clone();
        if let Some(separator) = self.line_separator {
            styled.line_separator = separator;
        }
        if let Some(encoding) = &self.encoding
            && format.encoding.to_uppercase().starts_with("UTF-")
        {
            styled.encoding.clone_from(encoding);
            styled.bom = self.bom.unwrap_or(false);
        }
        styled
    }
}

/// A plugin that says how files are written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleDef {
    plugin: PluginId,
    implementation: String,
    sources: Vec<String>,
}

impl StyleDef {
    /// Whether one of the files with its rules may be about the file at `path`.
    fn is_about(&self, path: &Path) -> bool {
        path.ancestors()
            .skip(1)
            .any(|folder| self.sources.iter().any(|name| folder.join(name).is_file()))
    }
}

/// A file style extension of `plugin`.
pub fn style_def(plugin: &PluginId, payload: &Value) -> Result<StyleDef> {
    #[derive(Deserialize)]
    struct Payload {
        #[serde(rename = "impl")]
        implementation: String,
        sources: Vec<String>,
    }
    let Payload {
        implementation,
        sources,
    } = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", FILE_STYLE_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(StyleDef {
        plugin: plugin.clone(),
        implementation,
        sources,
    })
}

#[derive(Default)]
pub struct FileStyles {
    defs: RwLock<Vec<StyleDef>>,
    caller: OnceLock<Box<Caller>>,
    listeners: Listeners,
}

impl std::fmt::Debug for FileStyles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileStyles")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl FileStyles {
    /// How the plugins' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: StyleDef) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
        self.listeners.notify(CHANGED, Value::Null);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let removed = {
            let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
            let before = defs.len();
            defs.retain(|def| &def.plugin != plugin);
            defs.len() != before
        };
        if removed {
            self.listeners.notify(CHANGED, Value::Null);
        }
    }

    /// The file at `path` was saved: rules in it hold from now on.
    pub fn saved(&self, path: &Path) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        let holds_rules = {
            let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
            defs.iter()
                .any(|def| def.sources.iter().any(|source| source == name))
        };
        if holds_rules {
            self.listeners.notify(CHANGED, Value::Null);
        }
    }

    /// Tells `endpoint` when indentation may have changed.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// How the file at `path` is to be written. A plugin that fails says nothing: a file is
    /// opened and saved without it.
    pub fn of(&self, path: &Path) -> FileStyle {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner()).clone();
        let mut style = FileStyle::default();
        for def in defs.iter().filter(|def| def.is_about(path)) {
            let Some(caller) = self.caller.get() else {
                break;
            };
            let args = json!({ "path": path });
            let answer =
                caller(&def.plugin, &def.implementation, STYLE, &args).and_then(|answer| {
                    serde_json::from_value::<FileStyle>(answer).map_err(|e| {
                        Error::new("plugin.result.invalid").with("reason", e.to_string())
                    })
                });
            match answer {
                Ok(answer) => style = style.or(answer),
                Err(error) => {
                    tracing::warn!(plugin = def.plugin.as_str(), %error, "the style of a file is unknown");
                }
            }
        }
        style
    }
}

#[cfg(test)]
#[path = "file_styles_test.rs"]
mod tests;
