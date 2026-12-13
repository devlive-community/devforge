//! Where the class file a decompiled file stands for is, and the class files read with it.
//!
//! A decompiled file's path names the class file's own after the scheme, its extension
//! `.java` for `.class`: `decompiled:///jar/libs/a.jar!/org/A.java` for
//! `jar:///libs/a.jar!/org/A.class`, `decompiled:///jrt/<jdk>/lib/modules!/java.base/java/lang/String.java`
//! for a class of a JDK's runtime image, `decompiled:///file/<folder>/A.java` for a class file
//! on disk. Its bytecode view is at the same path in the `bytecode` scheme, as `.class`. A nested class (`A$B`) stands for the class that holds it, and the nested classes
//! of the one decompiled are read with it, so they are written inside it.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

/// The scheme of decompiled files.
pub const SCHEME: &str = "decompiled";
/// The scheme of the bytecode views of class files, at the same paths.
pub const BYTECODE: &str = "bytecode";

/// Where a class file is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A class file on disk.
    File(PathBuf),
    /// An entry of a JAR (or ZIP) file: `org/A.class`.
    Jar { archive: PathBuf, entry: String },
    /// An entry of a JMOD file: `classes/org/A.class`.
    Jmod { archive: PathBuf, entry: String },
    /// A resource of a JDK runtime image (`lib/modules`): `/java.base/java/lang/String.class`.
    Image { image: PathBuf, entry: String },
}

impl Origin {
    /// The class file the decompiled file at `path` stands for.
    pub fn parse(path: &str) -> Result<Self> {
        let invalid = || Error::new("decompiler.path-invalid").with("path", path);
        let rest = [SCHEME, BYTECODE]
            .iter()
            .find_map(|scheme| path.strip_prefix(scheme)?.strip_prefix(":///"))
            .ok_or_else(invalid)?;
        let (scheme, inner) = rest.split_once('/').ok_or_else(invalid)?;
        let inner = format!("/{inner}");
        let inner = match inner.strip_suffix(".java") {
            Some(stem) => format!("{stem}.class"),
            None if inner.ends_with(".class") => inner,
            None => return Err(invalid()),
        };
        let split = |inner: &str| -> Result<(PathBuf, String)> {
            let (archive, entry) = inner.split_once("!/").ok_or_else(invalid)?;
            if entry.contains("!/") {
                // An archive inside an archive is not read.
                return Err(Error::new("decompiler.nested-archive").with("path", path));
            }
            Ok((local(archive), entry.to_string()))
        };
        match scheme {
            "file" => Ok(Self::File(local(&inner))),
            "jar" => {
                let (archive, entry) = split(&inner)?;
                let is_jmod = archive.extension().is_some_and(|e| e == "jmod");
                Ok(if is_jmod {
                    Self::Jmod { archive, entry }
                } else {
                    Self::Jar { archive, entry }
                })
            }
            "jrt" => {
                let (image, entry) = split(&inner)?;
                Ok(Self::Image {
                    image,
                    entry: format!("/{entry}"),
                })
            }
            _ => Err(Error::new("decompiler.scheme-unsupported").with("scheme", scheme)),
        }
    }
}

/// The local path of a path's text (`/C:/x` on Windows is `C:/x`).
fn local(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let drive =
        bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':';
    PathBuf::from(if drive { &text[1..] } else { text })
}

/// The class a class file named `entry` belongs to: the top-level class holding it, by its
/// name in the same place (`org/A$B.class` → `org/A.class`), when `exists` says it is there.
pub fn top_level(entry: &str, exists: impl Fn(&str) -> bool) -> String {
    let (folder, name) = entry.rsplit_once('/').map_or(("", entry), |(f, n)| (f, n));
    let Some((outer, _)) = name.split_once('$') else {
        return entry.to_string();
    };
    let candidate = if folder.is_empty() {
        format!("{outer}.class")
    } else {
        format!("{folder}/{outer}.class")
    };
    if exists(&candidate) {
        candidate
    } else {
        entry.to_string()
    }
}

/// Of `names`, the class files of `entry`'s class and of the classes nested in it
/// (`org/A.class`, `org/A$B.class`, `org/A$B$1.class`), the class itself first.
pub fn family<'a>(entry: &str, names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let Some(stem) = entry.strip_suffix(".class") else {
        return vec![entry.to_string()];
    };
    let nested = format!("{stem}$");
    let mut found: Vec<String> = names
        .into_iter()
        .filter(|name| name.starts_with(&nested) && name.ends_with(".class"))
        .map(str::to_string)
        .collect();
    found.sort();
    found.insert(0, entry.to_string());
    found
}

/// The paths of the files in `folder`.
pub fn files_in(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().display().to_string())
        .collect()
}

#[cfg(test)]
#[path = "origin_test.rs"]
mod tests;
