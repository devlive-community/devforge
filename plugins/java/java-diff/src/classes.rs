//! The classes the compared sources compile against: a JDK's and the libraries' jars, read
//! into a [`ClassSet`] from their class files.

use std::path::{Path, PathBuf};

use devforge_java_resolve::ClassSet;
use devforge_java_stubs::{JdkClasses, binary_stub};
use devforge_jvm_api::archive::{JImage, Jar};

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

/// Adds the classes of the JDK at `home`.
pub fn add_jdk(classes: &mut ClassSet, home: &Path) -> Result<(), String> {
    match JdkClasses::of(home).map_err(|e| format!("not a JDK: {} ({e:?})", home.display()))? {
        JdkClasses::Image(path) => {
            let image = JImage::open(&path).map_err(|e| format!("{}: {e:?}", path.display()))?;
            let names = image
                .names()
                .map_err(|e| format!("{}: {e:?}", path.display()))?;
            for name in names.iter().filter(|name| name.ends_with(".class")) {
                let Some(module) = name.split('/').nth(1) else {
                    continue;
                };
                let Ok(Some(bytes)) = image.read(name) else {
                    continue;
                };
                let mut nested = |internal: &str| {
                    image
                        .read(&format!("/{module}/{internal}.class"))
                        .ok()
                        .flatten()
                };
                if let Ok(Some(stub)) = binary_stub(&bytes, &mut nested) {
                    classes.add_stub(&stub);
                }
            }
            Ok(())
        }
        JdkClasses::Jar(path) => add_jar(classes, &path),
    }
}

/// Adds the classes of the jar at `path`.
pub fn add_jar(classes: &mut ClassSet, path: &Path) -> Result<(), String> {
    let jar = Jar::open(path).map_err(|e| format!("{}: {e:?}", path.display()))?;
    for name in jar.entries().iter().filter(|name| name.ends_with(".class")) {
        let Ok(Some(bytes)) = jar.read(name) else {
            continue;
        };
        let mut nested = |internal: &str| jar.read(&format!("{internal}.class")).ok().flatten();
        if let Ok(Some(stub)) = binary_stub(&bytes, &mut nested) {
            classes.add_stub(&stub);
        }
    }
    Ok(())
}
