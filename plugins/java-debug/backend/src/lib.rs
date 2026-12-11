//! The Java debugger plugin (`org.devlive.devforge.java-debug`): Microsoft's java-debug, run
//! inside Eclipse JDT LS, as the IDE's `java` debug adapter.
//!
//! java-debug is an OSGi bundle of JDT LS. The plugin names its jar (the plugin resource
//! `debug`) at the Java language server plugin's extension point
//! `org.devlive.devforge.java-jdt.bundles`, so the server loads it. To debug, the IDE asks
//! `adapter` (`{project, type}`); the plugin has the project's server run java-debug's
//! command [`START_SESSION`] (the service `devforge:java-jdt/commands@1.0.0`, which starts the
//! server first if need be) and answers the local port the session listens on. The
//! IDE then speaks the Debug Adapter Protocol with it there; the server finds the sources of the
//! program's frames in the project.
//!
//! Errors: `java-debug.no-project`, `java-debug.no-port`, and those of the service.

use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, SerialPlugin};
use serde_json::{Value, json};

/// The implementation the debug adapter names.
pub const IMPLEMENTATION: &str = "adapter";
/// The method the IDE asks it.
pub const ADAPTER: &str = "adapter";
/// The service running the language server's commands.
pub const COMMANDS: &str = "devforge:java-jdt/commands@1.0.0";
/// The server's command starting a debug session, answering its port.
pub const START_SESSION: &str = "vscode.java.startDebugSession"; // df-allow: forbidden-words java-debug's command name
/// How long the server may take, preparing and starting it included; a little less than the
/// IDE waits for the answer.
const START_TIMEOUT: Duration = Duration::from_secs(14 * 60);

/// The port in the server's answer to [`START_SESSION`]: a number.
pub fn port_of(answer: &Value) -> Result<u16> {
    answer
        .as_u64()
        .or_else(|| answer.as_str().and_then(|text| text.trim().parse().ok()))
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port > 0)
        .ok_or_else(|| Error::new("java-debug.no-port"))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DebugPlugin;

impl DebugPlugin {
    fn adapter(host: &Host, args: &Value) -> Result<Value> {
        let project = args["project"]
            .as_str()
            .filter(|project| !project.is_empty())
            .ok_or_else(|| Error::new("java-debug.no-project"))?;
        let answer = host.call_service(
            COMMANDS,
            "execute",
            json!({ "project": project, "command": START_SESSION }),
            START_TIMEOUT,
        )?;
        Ok(json!({ "host": "127.0.0.1", "port": port_of(&answer)? }))
    }
}

impl SerialPlugin for DebugPlugin {
    fn call_extension(
        &mut self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation == IMPLEMENTATION && method == ADAPTER {
            Self::adapter(host, &args)
        } else {
            Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method))
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
