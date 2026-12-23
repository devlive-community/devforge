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
//! To replace changed classes in the running JVM the IDE asks `reload` (`{project}`): the
//! plugin has the server compile what changed ([`BUILD`]) and names java-debug's own request
//! [`REDEFINE`], which hands the JVM the classes compiled since the last time.
//!
//! The JVM takes only classes shaped like those it loaded, which may be another compiler's: the
//! service [`CLASSES`] looks at them before the program loads any and compiles the changed ones
//! the same way. java-debug notices only changes of classes the server knows, so the server
//! looks at them before the program starts, too.
//!
//! Errors: `java-debug.no-project`, `java-debug.no-port`, `java-debug.build-errors`,
//! `java-debug.build-failed`, and those of the service.

use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin};
use serde_json::{Value, json};

/// The implementation the debug adapter names.
pub const IMPLEMENTATION: &str = "adapter";
/// The method the IDE asks it.
pub const ADAPTER: &str = "adapter";
/// The service running the language server's commands.
pub const COMMANDS: &str = "devforge:java-jdt/commands@1.0.0";
/// The service keeping changed classes such that a JVM takes them.
pub const CLASSES: &str = "devforge:jvm/classes@1.0.0";
/// The server's command starting a debug session, answering its port.
pub const START_SESSION: &str = "vscode.java.startDebugSession"; // df-allow: forbidden-words java-debug's command name
/// The method the IDE asks to put changed code into the program.
pub const RELOAD: &str = "reload";
/// The server's command compiling what changed, answering how that went.
pub const BUILD: &str = "vscode.java.buildWorkspace"; // df-allow: forbidden-words java-debug's command name
/// java-debug's request replacing the changed classes of the program.
pub const REDEFINE: &str = "redefineClasses";
/// How long the server may take to compile what changed.
const BUILD_TIMEOUT: Duration = Duration::from_secs(5 * 60);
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

/// Whether the server's answer to [`BUILD`] says that everything compiled: a status, 1 for
/// success and 2 for errors in the code.
pub fn built(answer: &Value) -> Result<()> {
    match answer.as_u64() {
        Some(1) => Ok(()),
        Some(2) => Err(Error::new("java-debug.build-errors")),
        _ => Err(Error::new("java-debug.build-failed")),
    }
}

fn project(args: &Value) -> Result<&str> {
    args["project"]
        .as_str()
        .filter(|project| !project.is_empty())
        .ok_or_else(|| Error::new("java-debug.no-project"))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DebugPlugin;

impl DebugPlugin {
    /// Has the server compile what changed; answers how that went.
    fn build(host: &Host, project: &str) -> Result<Value> {
        // The command takes its parameters as JSON text.
        let parameters = json!({ "isFullBuild": false }).to_string();
        host.call_service(
            COMMANDS,
            "execute",
            json!({ "project": project, "command": BUILD, "arguments": [parameters] }),
            BUILD_TIMEOUT,
        )
    }

    /// Asks the classes service `method`; without it, or when it fails, the server's classes
    /// are used as they are.
    fn classes(host: &Host, method: &str, project: &str) {
        let _ = host.call_service(
            CLASSES,
            method,
            json!({ "project": project }),
            BUILD_TIMEOUT,
        );
    }

    fn adapter(host: &Host, args: &Value) -> Result<Value> {
        let project = project(args)?;
        let answer = host.call_service(
            COMMANDS,
            "execute",
            json!({ "project": project, "command": START_SESSION }),
            START_TIMEOUT,
        )?;
        // Errors in the code do not keep what was built from being debugged.
        let _ = Self::build(host, project);
        Self::classes(host, "remember", project);
        Ok(json!({ "host": "127.0.0.1", "port": port_of(&answer)? }))
    }

    fn reload(host: &Host, args: &Value) -> Result<Value> {
        let project = project(args)?;
        built(&Self::build(host, project)?)?;
        Self::classes(host, "recompile", project);
        Ok(json!({ "request": REDEFINE }))
    }
}

impl Plugin for DebugPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (IMPLEMENTATION, ADAPTER) => Self::adapter(host, &args),
            (IMPLEMENTATION, RELOAD) => Self::reload(host, &args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
