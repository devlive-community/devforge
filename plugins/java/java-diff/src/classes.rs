//! The JDK the compared sources compile against. Its classes and the libraries' are read
//! with [`devforge_java_resolve::add_jdk`] and [`devforge_java_resolve::add_jar`].

use std::path::{Path, PathBuf};

/// The JDK to compare with: `JAVA_HOME`, else on macOS the one `/usr/libexec/java_home`
/// names, else the one `java` on the `PATH` belongs to.
pub fn default_jdk() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("JAVA_HOME").map(PathBuf::from)
        && home.join("bin").is_dir()
    {
        return Some(home);
    }
    if cfg!(target_os = "macos") {
        let found = std::process::Command::new("/usr/libexec/java_home")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()));
        if let Some(home) = found.filter(|home| home.join("bin").is_dir()) {
            return Some(home);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(if cfg!(windows) { "java.exe" } else { "java" }))
        .find(|java| java.is_file())
        .and_then(|java| std::fs::canonicalize(java).ok())
        .and_then(|java| Some(java.parent()?.parent()?.to_path_buf()))
}

/// The feature version of the JDK at `home` (`21` of `21.0.2`), from its `release` file.
pub fn jdk_version(home: &Path) -> Option<u32> {
    let release = std::fs::read_to_string(home.join("release")).ok()?;
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))?
        .trim()
        .trim_matches('"');
    let feature = version.strip_prefix("1.").unwrap_or(version);
    feature
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}
