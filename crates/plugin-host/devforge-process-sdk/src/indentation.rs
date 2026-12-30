//! How the project says a file is indented, as a formatter is told.

use serde::Deserialize;
use serde_json::Value;

/// `indentation` of a formatter's arguments; what is `None` is left to the plugin's settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Indentation {
    pub tabs: Option<bool>,
    /// The columns of a level.
    pub size: Option<u8>,
    /// The columns of a tab.
    pub tab_width: Option<u8>,
}

impl Indentation {
    /// That of `args`, the arguments of `format`.
    pub fn of(args: &Value) -> Self {
        args.get("indentation")
            .and_then(|given| Self::deserialize(given).ok())
            .unwrap_or_default()
    }

    /// The columns of a level, else `setting`.
    pub fn size_or(&self, setting: usize) -> usize {
        self.size.map_or(setting, usize::from)
    }
}

#[cfg(test)]
#[path = "indentation_test.rs"]
mod tests;
