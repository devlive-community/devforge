//! What a project's Python can import that is not the project's: its standard library and the
//! packages installed for it.

use std::path::{Path, PathBuf};

use devforge_native::libraries::answer;
use devforge_native::sdk;
use serde_json::Value;

const ASK: &str = "
import os, sys, sysconfig
print('.'.join(map(str, sys.version_info[:3])))
print(sysconfig.get_path('stdlib'))
for path in sys.path:
    if os.path.basename(path) in ('site-packages', 'dist-packages'):
        print(path)
";

/// The libraries `said`, what the interpreter answered, tells of.
fn read(said: &str) -> Vec<(String, PathBuf)> {
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let version = lines.next().unwrap_or_default();
    let mut found = Vec::new();
    for (at, line) in lines.enumerate() {
        let path = PathBuf::from(line);
        let name = if at == 0 {
            format!("Python {version}")
        } else {
            let name = path.file_name().unwrap_or_default();
            format!("Python {version} {}", name.to_string_lossy())
        };
        found.push((name, path));
    }
    found
}

/// The libraries of the Python at `interpreter`.
pub fn libraries(interpreter: &Path) -> Value {
    let said = sdk::ask(interpreter, &["-c", ASK]).unwrap_or_default();
    let mut found = read(&said).into_iter();
    let own = found.next();
    answer(own, found)
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
