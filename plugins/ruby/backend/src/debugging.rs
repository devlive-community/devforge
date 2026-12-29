//! Debugging what Ruby runs. `debugger.rb` runs in the program, before it; it listens on a local
//! port, stops the program and looks into it. [`adapt`], in this program started once more, is
//! between it and the IDE.

use std::path::Path;

use devforge_base::{Error, Result};
use devforge_native::line_adapter::adapt;
use devforge_native::lldb::{free_port, ready};
use serde_json::{Value, json};

const PROGRAM: &str = include_str!("debugger.rb");
/// What Ruby finds the program by: a path in `RUBYOPT` could have no space.
const NAME: &str = "devforge_debugger";
pub const ADAPT: &str = "--debug-adapter";

fn io(error: &std::io::Error) -> Error {
    Error::new("ruby.io").with("reason", error.to_string())
}

/// How the IDE debugs what `launch` runs; `data` is a folder of the plugin.
pub fn answer(mut launch: Value, data: &Path) -> Result<Value> {
    let folder = data.join("debugger");
    std::fs::create_dir_all(&folder).map_err(|e| io(&e))?;
    let program = folder.join(NAME).with_extension("rb");
    if std::fs::read_to_string(&program).ok().as_deref() != Some(PROGRAM) {
        std::fs::write(&program, PROGRAM).map_err(|e| io(&e))?;
    }
    let port = free_port()?;
    // The first Ruby takes it; another that the debugged one starts runs without a debugger.
    let flag = folder.join(format!("debug-{port}"));
    std::fs::write(&flag, "").map_err(|e| io(&e))?;
    let env = &mut launch["env"];
    let own = |env: &Value, name: &str| {
        let given = env[name].as_str().map(String::from);
        given
            .or_else(|| std::env::var(name).ok())
            .unwrap_or_default()
    };
    let options = own(env, "RUBYOPT");
    env["RUBYOPT"] = json!(format!("-r{NAME} {options}").trim_end());
    let own = own(env, "RUBYLIB");
    let own = std::env::split_paths(&own).filter(|folder| !folder.as_os_str().is_empty());
    let folders: Vec<_> = std::iter::once(folder.clone()).chain(own).collect();
    let folders = std::env::join_paths(folders)
        .map_err(|e| Error::new("ruby.io").with("reason", e.to_string()))?;
    env["RUBYLIB"] = json!(folders.to_string_lossy());
    env["DEVFORGE_RUBY_PORT"] = json!(port.to_string());
    env["DEVFORGE_RUBY_FLAG"] = json!(flag);
    Ok(json!({
        "request": "attach",
        "arguments": { "port": port },
        "launch": launch,
        "waitFor": ready(port),
    }))
}

/// How the IDE starts the debug adapter.
pub fn adapter() -> Result<Value> {
    let program = std::env::current_exe().map_err(|e| io(&e))?;
    Ok(json!({ "command": program, "args": [ADAPT] }))
}

/// Runs the debug adapter when `args` name it; false when they do not.
pub fn part(args: &[String]) -> bool {
    let named = args.first().is_some_and(|arg| arg == ADAPT);
    if named {
        // Ruby itself knows which lines run, and says where a breakpoint is.
        adapt(std::io::stdin().lock(), std::io::stdout(), &|_, _, line| {
            Some(line)
        });
    }
    named
}
