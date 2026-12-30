//! The .gitignore plugin's code: `completion` of its language service, the files and
//! folders that a rule can name.

use devforge_base::{Error, Result};
use devforge_ignore::Reach;
use devforge_process_sdk::{Cx, Plugin};
use serde_json::Value;

/// The .gitignore plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct GitignorePlugin;

impl Plugin for GitignorePlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != ("rules", "completion") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        devforge_ignore::answer(args, Reach::Everywhere)
    }
}
