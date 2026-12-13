//! The shared index bundle of a JDK: the stub indexes of its class files, built once and
//! mounted in every project that compiles against it.
//!
//! A JDK's classes are read from its runtime image (`lib/modules`, JDK 9 and later) or from
//! `rt.jar` (JDK 8: `jre/lib/rt.jar`, or `lib/rt.jar` in a runtime alone). A class in the
//! image is at `jrt:lib/modules!/<module>/<path>.class`, one in `rt.jar` at
//! `jar:<rt.jar>!/<path>.class`, each with the file's path relative to the JDK's folder
//! (`jar:jre/lib/rt.jar!/java/lang/A.class`): no path in a bundle names the machine it was
//! built on, and the IDE finds the class with the JDK's folder the bundle is mounted with.
//!
//! The bundle's key names the JDK's version and its content (its `release` file and the size
//! of the file its classes come from), so the same JDK has the same key on every machine.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_index::{Entries, SharedBuilder, offsets_value};
use devforge_jvm_api::archive::{JImage, Jar};

use crate::binary::binary_stub;
use crate::keys::stub_keys;

/// Where a JDK's classes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JdkClasses {
    /// The runtime image.
    Image(PathBuf),
    /// `rt.jar`.
    Jar(PathBuf),
}

impl JdkClasses {
    /// The classes of the JDK at `home`; `java.jdk.invalid` (`path`) when it has none.
    pub fn of(home: &Path) -> Result<Self> {
        let image = home.join(IMAGE);
        if image.is_file() {
            return Ok(Self::Image(image));
        }
        for jar in [home.join("jre/lib/rt.jar"), home.join("lib/rt.jar")] {
            if jar.is_file() {
                return Ok(Self::Jar(jar));
            }
        }
        Err(Error::new("java.jdk.invalid").with("path", home.display().to_string()))
    }

    fn path(&self) -> &Path {
        match self {
            Self::Image(path) | Self::Jar(path) => path,
        }
    }
}

/// The runtime image's path in a JDK.
pub const IMAGE: &str = "lib/modules";
/// How a bundle names its files: raised when that changes, so bundles are made again.
const LAYOUT: u32 = 2;

/// The key of the bundle of the JDK at `home`: `jdk-<version>-<hash>`.
pub fn jdk_key(home: &Path) -> Result<String> {
    let classes = JdkClasses::of(home)?;
    let release = std::fs::read(home.join("release")).unwrap_or_default();
    let size = std::fs::metadata(classes.path())
        .map_err(|e| io_error(classes.path(), &e))?
        .len();
    let version = String::from_utf8_lossy(&release)
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))
        .map(|value| value.trim().trim_matches('"').to_string())
        .unwrap_or_default();
    let version: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(32)
        .collect();
    let mut identity = release;
    identity.extend_from_slice(&size.to_le_bytes());
    identity.extend_from_slice(&LAYOUT.to_le_bytes());
    let hash: String = devforge_index::hash(&identity)[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(if version.is_empty() {
        format!("jdk-{hash}")
    } else {
        format!("jdk-{version}-{hash}")
    })
}

/// The bundle `key` of the stub indexes `versions` (id and version) of the JDK at `home`.
/// `check` is asked between classes, with the share done; an error it gives stops the build.
pub fn jdk_bundle(
    home: &Path,
    key: &str,
    versions: &[(String, u32)],
    check: &mut dyn FnMut(f32) -> Result<()>,
) -> Result<SharedBuilder> {
    let mut builder = SharedBuilder::new(key, versions);
    match JdkClasses::of(home)? {
        JdkClasses::Image(path) => {
            let image = JImage::open(&path)?;
            let names: Vec<String> = image
                .names()?
                .into_iter()
                .filter(|name| name.ends_with(".class"))
                .collect();
            for (done, name) in names.iter().enumerate() {
                check(done as f32 / names.len().max(1) as f32)?;
                let Some(module) = name.split('/').nth(1) else {
                    continue;
                };
                let Some(bytes) = image.read(name)? else {
                    continue;
                };
                let mut nested = |internal: &str| {
                    image
                        .read(&format!("/{module}/{internal}.class"))
                        .ok()
                        .flatten()
                };
                add(
                    &mut builder,
                    &format!("jrt:{IMAGE}!{name}"),
                    &bytes,
                    &mut nested,
                );
            }
        }
        JdkClasses::Jar(path) => {
            let jar = Jar::open(&path)?;
            let names: Vec<&String> = jar
                .entries()
                .iter()
                .filter(|name| name.ends_with(".class"))
                .collect();
            let relative = path.strip_prefix(home).unwrap_or(&path);
            let prefix = format!("jar:{}!/", relative.to_string_lossy().replace('\\', "/"));
            for (done, name) in names.iter().enumerate() {
                check(done as f32 / names.len().max(1) as f32)?;
                let Some(bytes) = jar.read(name)? else {
                    continue;
                };
                let mut nested =
                    |internal: &str| jar.read(&format!("{internal}.class")).ok().flatten();
                add(
                    &mut builder,
                    &format!("{prefix}{name}"),
                    &bytes,
                    &mut nested,
                );
            }
        }
    }
    Ok(builder)
}

/// Adds the stub keys of one class file; a nested class or a file that cannot be read adds
/// nothing.
fn add(
    builder: &mut SharedBuilder,
    path: &str,
    bytes: &[u8],
    nested: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) {
    let Ok(Some(stub)) = binary_stub(bytes, nested) else {
        return;
    };
    let found: HashMap<String, Entries> = stub_keys(&stub)
        .into_iter()
        .map(|(index, keys)| {
            let entries = keys
                .into_iter()
                .map(|(key, at)| (key.into_bytes(), offsets_value(at)))
                .collect();
            (index.to_string(), entries)
        })
        .collect();
    builder.add(path, &found);
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("java.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "jdk_test.rs"]
mod tests;
