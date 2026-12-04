//! Parsing `plugin.toml` with errors that point at the offending line.

use devforge_base::{Error, Result};

use crate::model::Manifest;

/// The manifest schema this build understands.
pub const SCHEMA_VERSION: u32 = 1;

impl Manifest {
    /// Parses a manifest. Syntax and type errors carry the 1-based `line` and `column`.
    pub fn parse(text: &str) -> Result<Self> {
        // Check the schema first so a newer manifest gets a clear error instead of field
        // errors about things this build does not know.
        if let Ok(table) = text.parse::<toml::Table>()
            && let Some(schema) = table.get("schema").and_then(toml::Value::as_integer)
            && schema != i64::from(SCHEMA_VERSION)
        {
            return Err(Error::new("manifest.schema.unsupported")
                .with("found", schema)
                .with("supported", u64::from(SCHEMA_VERSION)));
        }
        toml::from_str::<Self>(text).map_err(|err| {
            let mut error =
                Error::new("manifest.invalid").with("reason", err.message().to_string());
            if let Some(span) = err.span() {
                let before = &text[..span.start.min(text.len())];
                let line = before.matches('\n').count() + 1;
                let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
                error = error
                    .with("line", line as u64)
                    .with("column", column as u64);
            }
            error
        })
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self)
            .map_err(|err| Error::new("manifest.encode-failed").with("reason", err.to_string()))
    }
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
