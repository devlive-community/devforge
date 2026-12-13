//! `lib/ct.sym`: the APIs of earlier Java releases, what `javac --release N` compiles against.
//!
//! It is a zip of `.sig` files, class files stripped to their API. Each top directory is named
//! by the releases it serves, a character each (`9`, `A` for 10, `B` for 11...): `89ABC/` holds
//! what releases 8 to 12 share. Since JDK 17 a module directory follows
//! (`9A/java.base/java/lang/Object.sig`); before, classes stood right under the releases and
//! module descriptors under `<releases>-modules/`.

use std::collections::BTreeSet;
use std::path::Path;

use devforge_base::Result;

use crate::zipfile::Zip;

/// A `.sig` file of ct.sym.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtEntry {
    /// The releases it serves.
    pub releases: BTreeSet<u32>,
    /// Its module, when ct.sym says it.
    pub module: Option<String>,
    /// The class it describes, by its path without extension (`java/lang/Object`), or
    /// `module-info`.
    pub class: String,
    /// The entry to read.
    pub entry: String,
}

#[derive(Debug)]
pub struct CtSym {
    zip: Zip,
    entries: Vec<CtEntry>,
}

impl CtSym {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self::new(Zip::open(path)?))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Ok(Self::new(Zip::from_bytes(bytes)?))
    }

    fn new(zip: Zip) -> Self {
        let entries = zip.names().iter().filter_map(|name| entry(name)).collect();
        Self { zip, entries }
    }

    /// Every release it describes.
    pub fn releases(&self) -> BTreeSet<u32> {
        self.entries
            .iter()
            .flat_map(|e| e.releases.iter().copied())
            .collect()
    }

    /// The classes of `release`.
    pub fn classes(&self, release: u32) -> impl Iterator<Item = &CtEntry> {
        self.entries
            .iter()
            .filter(move |e| e.class != "module-info" && e.releases.contains(&release))
    }

    /// The module descriptors of `release`.
    pub fn modules(&self, release: u32) -> impl Iterator<Item = &CtEntry> {
        self.entries
            .iter()
            .filter(move |e| e.class == "module-info" && e.releases.contains(&release))
    }

    /// The bytes of the `.sig` file `entry`, a class file.
    pub fn read(&self, entry: &str) -> Result<Option<Vec<u8>>> {
        self.zip.read(entry)
    }
}

/// The release a character of a directory name stands for.
fn release(c: char) -> Option<u32> {
    match c {
        '0'..='9' => c.to_digit(10),
        'A'..='Z' => Some(u32::from(c) - u32::from('A') + 10),
        _ => None,
    }
}

fn entry(name: &str) -> Option<CtEntry> {
    let (top, rest) = name.split_once('/')?;
    let path = rest.strip_suffix(".sig")?;
    let (letters, modules_dir) = match top.strip_suffix("-modules") {
        Some(letters) => (letters, true),
        None => (top, false),
    };
    let releases: BTreeSet<u32> = letters.chars().map(release).collect::<Option<_>>()?;
    if releases.is_empty() {
        return None;
    }
    // A module name has a dot; the first directory of a package path never does.
    let (module, class) = match path.split_once('/') {
        Some((first, class)) if modules_dir || first.contains('.') => {
            (Some(first.to_string()), class)
        }
        _ => (None, path),
    };
    if modules_dir && class != "module-info" {
        return None;
    }
    Some(CtEntry {
        releases,
        module,
        class: class.to_string(),
        entry: name.to_string(),
    })
}
