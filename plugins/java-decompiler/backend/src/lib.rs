//! The Java decompiler plugin's code: the `decompiled` file system (implementation
//! `decompiler`), whose files are the Java source of class files, decompiled by Vineflower in
//! the JVM Bridge plugin's sidecar (`jvm/decompiler-bridge`).
//!
//! The IDE opens a class file (`*.class`, in a JAR, a JMOD, a JDK runtime image or on disk) as
//! the decompiled file standing for it (see [`origin`]), and reads it with `read` (`{path}` →
//! `{text}`). The class files of the class and of the classes nested in it are read here and
//! sent to the sidecar; the last texts made are kept, so opening one again is immediate.
//!
//! The `bytecode` file system (implementation `bytecode`) is the other view of the same files:
//! the class file's declarations and instructions (see [`bytecode`]), at the same path.

pub mod bytecode;
pub mod origin;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use devforge_base::{Error, Result};
use devforge_jvm_api::archive::{JImage, Jar, Jmod};
use devforge_jvm_api::classfile::ClassFile;
use devforge_process_sdk::{Cx, Host, Plugin, PluginMutex};
use serde_json::{Value, json};

use crate::origin::{Origin, family, files_in, top_level};

/// The JVM Bridge plugin's service.
pub const INTERFACE: &str = "devforge:jvm-bridge/sidecar@1.0.0";
/// What the sidecar is for, as the JVM Bridge plugin keeps it.
pub const PURPOSE: &str = "decompiler";
/// The Java method that decompiles.
pub const METHOD: &str = "decompiler/decompile";
/// The longest one class may take to decompile.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// Decompiled texts kept.
const KEPT: usize = 32;
/// Class files of one class (with its nested ones) sent at most.
const MAX_CLASSES: usize = 512;

/// The class files of one class to decompile: their names where they are kept and their bytes,
/// the class itself first.
pub type ClassFiles = Vec<(String, Vec<u8>)>;

/// The Java decompiler plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct DecompilerPlugin {
    /// The last texts made, by path, the newest last.
    kept: PluginMutex<VecDeque<(String, String)>>,
    /// Runtime images read, by file: they are large and read often.
    images: PluginMutex<HashMap<PathBuf, Arc<Image>>>,
}

/// A JDK runtime image with its resource names.
#[derive(Debug)]
struct Image {
    image: JImage,
    names: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
struct ReadArgs {
    path: String,
}

impl DecompilerPlugin {
    /// The Java source of the decompiled file at `path`.
    fn read(&self, host: &Host, path: &str) -> Result<String> {
        if let Some(text) = self
            .kept
            .lock()
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, t)| t.clone())
        {
            return Ok(text);
        }
        let origin = Origin::parse(path)?;
        let classes: ClassFiles = self
            .class_files(&origin)?
            .into_iter()
            .map(|(name, bytes)| (sidecar_name(&origin, &name, &bytes), bytes))
            .collect();
        let text = decompile(host, path, &classes)?;
        let mut kept = self.kept.lock();
        kept.retain(|(p, _)| p != path);
        kept.push_back((path.to_string(), text.clone()));
        while kept.len() > KEPT {
            kept.pop_front();
        }
        Ok(text)
    }

    /// The bytecode view of the class file at `path` (`bytecode:///…`, see [`origin`]): its
    /// top-level class, then each class nested in it.
    fn bytecode(&self, path: &str) -> Result<String> {
        let origin = Origin::parse(path)?;
        let mut text = String::new();
        for (index, (_, bytes)) in self.class_files(&origin)?.iter().enumerate() {
            if index > 0 {
                text.push('\n');
            }
            text.push_str(&bytecode::render(bytes)?);
        }
        Ok(text)
    }

    /// The class files to decompile for `origin`: its top-level class and the classes nested
    /// in it.
    fn class_files(&self, origin: &Origin) -> Result<ClassFiles> {
        match origin {
            Origin::File(file) => {
                let folder = file.parent().unwrap_or(Path::new("/"));
                let names = files_in(folder);
                let main = top_level(&file.display().to_string(), |candidate| {
                    Path::new(candidate).is_file()
                });
                read_all(&family(&main, names.iter().map(String::as_str)), |name| {
                    std::fs::read(name).map(Some).map_err(|e| {
                        Error::new("decompiler.io")
                            .with("path", name)
                            .with("reason", e.to_string())
                    })
                })
            }
            Origin::Jar { archive, entry } => {
                let jar = Jar::open(archive)?;
                let names: Vec<&str> = jar.entries().iter().map(String::as_str).collect();
                let main = top_level(entry, |candidate| names.contains(&candidate));
                read_all(&family(&main, names.iter().copied()), |name| jar.read(name))
            }
            Origin::Jmod { archive, entry } => {
                let jmod = Jmod::open(archive)?;
                let names: Vec<&str> = jmod.entries().iter().map(String::as_str).collect();
                let main = top_level(entry, |candidate| names.contains(&candidate));
                read_all(&family(&main, names.iter().copied()), |name| {
                    jmod.read(name)
                })
            }
            Origin::Image { image, entry } => {
                let image = self.image(image)?;
                let main = top_level(entry, |candidate| {
                    image.names.iter().any(|n| n == candidate)
                });
                read_all(
                    &family(&main, image.names.iter().map(String::as_str)),
                    |name| image.image.read(name),
                )
            }
        }
    }

    fn image(&self, path: &Path) -> Result<Arc<Image>> {
        if let Some(image) = self.images.lock().get(path) {
            return Ok(Arc::clone(image));
        }
        let image = JImage::open(path)?;
        let names = image.names()?;
        let read = Arc::new(Image { image, names });
        self.images
            .lock()
            .insert(path.to_path_buf(), Arc::clone(&read));
        Ok(read)
    }
}

/// The class files `names` read with `read`, the first one required.
pub fn read_all(
    names: &[String],
    read: impl Fn(&str) -> Result<Option<Vec<u8>>>,
) -> Result<ClassFiles> {
    let mut classes = Vec::new();
    for (index, name) in names.iter().take(MAX_CLASSES).enumerate() {
        match read(name)? {
            Some(bytes) => classes.push((name.clone(), bytes)),
            None if index == 0 => {
                return Err(Error::new("decompiler.class-missing").with("class", name.as_str()));
            }
            None => {}
        }
    }
    Ok(classes)
}

/// What the sidecar is asked for `classes`: each as a path in a class folder, so the nested
/// ones sit next to their class (`org/A.class`, `org/A$B.class`), and the class wanted.
pub fn request(classes: &[(String, Vec<u8>)]) -> Value {
    let engine = base64::engine::general_purpose::STANDARD;
    let entries: Vec<Value> = classes
        .iter()
        .map(|(name, bytes)| json!({ "name": name, "bytes": engine.encode(bytes) }))
        .collect();
    let main = classes
        .first()
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    json!({ "classes": entries, "main": main })
}

/// The path in a class folder of a class file: after the class it holds
/// (`org/a/B.class` for `org.a.B`), as the decompiler finds classes by their names; where it
/// is kept when it cannot be read (see [`class_path`]).
pub fn sidecar_name(origin: &Origin, name: &str, bytes: &[u8]) -> String {
    match ClassFile::parse(bytes) {
        Ok(class) if !class.name.is_empty() => format!("{}.class", class.name),
        _ => class_path(origin, name),
    }
}

/// The path in a class folder of class file `name` kept where `origin` says: a runtime
/// image's resource without its module, a JMOD's entry without `classes/`, a file on disk by
/// its name alone (its nested classes are next to it).
pub fn class_path(origin: &Origin, name: &str) -> String {
    match origin {
        Origin::Image { .. } => name
            .trim_start_matches('/')
            .split_once('/')
            .map_or_else(|| name.to_string(), |(_, path)| path.to_string()),
        Origin::Jmod { .. } => name.strip_prefix("classes/").unwrap_or(name).to_string(),
        Origin::Jar { .. } => name.to_string(),
        Origin::File(_) => Path::new(name)
            .file_name()
            .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned()),
    }
}

/// Decompiles `classes` on the sidecar.
fn decompile(host: &Host, path: &str, classes: &[(String, Vec<u8>)]) -> Result<String> {
    let dir = std::env::var_os("DEVFORGE_PLUGIN_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| Error::new("decompiler.unavailable"))?;
    let args = json!({
        "purpose": PURPOSE,
        "classpath": classpath(&dir),
        "method": METHOD,
        "params": request(classes),
        "timeoutMs": u64::try_from(TIMEOUT.as_millis()).unwrap_or(u64::MAX),
        "key": format!("decompile:{path}"),
        "project": path,
    });
    let answer = host.call_service(INTERFACE, "call", args, TIMEOUT)?;
    answer["text"].as_str().map(str::to_string).ok_or_else(|| {
        Error::new("plugin.result.invalid").with("reason", "no text from the sidecar")
    })
}

/// The jars of the plugin's package, relative to it, for the sidecar's class path.
pub fn classpath(plugin_dir: &Path) -> Vec<String> {
    let mut jars: Vec<String> = std::fs::read_dir(plugin_dir.join("lib"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".jar"))
        .map(|name| format!("lib/{name}"))
        .collect();
    jars.sort();
    jars
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.args.invalid").with("reason", e.to_string()))
}

impl Plugin for DecompilerPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("decompiler", "read") => {
                let ReadArgs { path } = parse(args)?;
                Ok(json!({ "text": self.read(cx.host(), &path)? }))
            }
            ("bytecode", "read") => {
                let ReadArgs { path } = parse(args)?;
                Ok(json!({ "text": self.bytecode(&path)? }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
