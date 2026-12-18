//! `lombok.config`: the files from the source's folder up to the first that stops bubbling
//! (`config.stopBubbling = true`) or the top, read from the top down so nearer files win.
//! Only the keys this plugin uses are kept.

use std::path::Path;

/// The keys of `lombok.config` the members depend on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `lombok.accessors.chain`: setters return `this`.
    pub chain: bool,
    /// `lombok.accessors.fluent`: accessors are named as the field, setters chain.
    pub fluent: bool,
    /// `lombok.accessors.prefix`: field name prefixes left out of accessor names.
    pub prefix: Vec<String>,
    /// `lombok.getter.noIsPrefix`: boolean getters start with `get`.
    pub no_is_prefix: bool,
    /// `lombok.log.fieldName`.
    pub log_field: String,
    /// `lombok.log.fieldIsStatic`.
    pub log_static: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            chain: false,
            fluent: false,
            prefix: Vec::new(),
            no_is_prefix: false,
            log_field: "log".to_string(),
            log_static: true,
        }
    }
}

fn truth(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

impl Config {
    /// Applies the lines of one `lombok.config`; whether it stops bubbling.
    pub fn apply(&mut self, text: &str) -> bool {
        let mut stop = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(key) = line.strip_prefix("clear ") {
                if key.trim() == "lombok.accessors.prefix" {
                    self.prefix.clear();
                }
                continue;
            }
            let (key, value, add) = if let Some((key, value)) = line.split_once("+=") {
                (key.trim(), value.trim(), true)
            } else if let Some((key, value)) = line.split_once("-=") {
                if key.trim() == "lombok.accessors.prefix" {
                    let value = value.trim();
                    self.prefix.retain(|p| p != value);
                }
                continue;
            } else if let Some((key, value)) = line.split_once('=') {
                (key.trim(), value.trim(), false)
            } else {
                continue;
            };
            match key {
                "config.stopBubbling" => stop = truth(value),
                "lombok.accessors.chain" => self.chain = truth(value),
                "lombok.accessors.fluent" => self.fluent = truth(value),
                "lombok.accessors.prefix" => {
                    if !add {
                        self.prefix.clear();
                    }
                    if !value.is_empty() {
                        self.prefix.push(value.to_string());
                    }
                }
                "lombok.getter.noIsPrefix" => self.no_is_prefix = truth(value),
                "lombok.log.fieldName" if !value.is_empty() => self.log_field = value.to_string(),
                "lombok.log.fieldIsStatic" => self.log_static = truth(value),
                _ => {}
            }
        }
        stop
    }

    /// The configuration for the source file at `path`.
    pub fn for_file(path: &Path) -> Config {
        let mut texts = Vec::new();
        for dir in path.ancestors().skip(1) {
            if let Ok(text) = std::fs::read_to_string(dir.join("lombok.config")) {
                let mut probe = Config::default();
                let stop = probe.apply(&text);
                texts.push(text);
                if stop {
                    break;
                }
            }
        }
        let mut config = Config::default();
        for text in texts.iter().rev() {
            config.apply(text);
        }
        config
    }
}

#[cfg(test)]
#[path = "config_test.rs"]
mod tests;
