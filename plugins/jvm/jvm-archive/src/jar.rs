//! JAR files, multi-release ones among them, and JMOD files.

use std::collections::BTreeMap;
use std::path::Path;

use devforge_base::Result;

use crate::zipfile::{Zip, malformed};

const VERSIONS: &str = "META-INF/versions/";
const MANIFEST: &str = "META-INF/MANIFEST.MF";

/// A JAR file (or any zip of classes).
#[derive(Debug)]
pub struct Jar {
    zip: Zip,
    multi_release: bool,
}

impl Jar {
    pub fn open(path: &Path) -> Result<Self> {
        Self::new(Zip::open(path)?)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::new(Zip::from_bytes(bytes)?)
    }

    fn new(zip: Zip) -> Result<Self> {
        let multi_release = match zip.read(MANIFEST)? {
            Some(manifest) => is_multi_release(&String::from_utf8_lossy(&manifest)),
            None => false,
        };
        Ok(Self { zip, multi_release })
    }

    /// The names of the files it holds.
    pub fn entries(&self) -> &[String] {
        self.zip.names()
    }

    /// Whether its manifest says `Multi-Release: true`.
    pub fn is_multi_release(&self) -> bool {
        self.multi_release
    }

    /// The bytes of the entry `name`, none when there is no such file.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        self.zip.read(name)
    }

    /// What the JAR holds as Java `release` sees it: each path (`a/B.class`) with the entry
    /// that serves it. In a multi-release JAR the entry of the highest version up to `release`
    /// under `META-INF/versions/` replaces the base one; with no release, or in a JAR that is
    /// not multi-release, the versioned entries are left out like the rest of `META-INF`'s.
    pub fn view(&self, release: Option<u32>) -> BTreeMap<String, String> {
        let mut found: BTreeMap<String, (u32, String)> = BTreeMap::new();
        for name in self.zip.names() {
            let (version, path) = match name.strip_prefix(VERSIONS) {
                Some(rest) => {
                    let Some((version, path)) = rest.split_once('/') else {
                        continue;
                    };
                    let Ok(version) = version.parse::<u32>() else {
                        continue;
                    };
                    let wanted = self.multi_release
                        && version >= 9
                        && release.is_some_and(|release| version <= release);
                    if !wanted {
                        continue;
                    }
                    (version, path)
                }
                None => (0, name.as_str()),
            };
            if path.is_empty() {
                continue;
            }
            match found.get(path) {
                Some((held, _)) if *held >= version => {}
                _ => {
                    found.insert(path.to_string(), (version, name.clone()));
                }
            }
        }
        found
            .into_iter()
            .map(|(path, (_, entry))| (path, entry))
            .collect()
    }
}

fn is_multi_release(manifest: &str) -> bool {
    // Only the main section counts: it ends at the first empty line.
    manifest
        .lines()
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| {
            name.trim().eq_ignore_ascii_case("Multi-Release")
                && value.trim().eq_ignore_ascii_case("true")
        })
}

/// What `jmod` writes before the zip.
const JMOD_MAGIC: &[u8; 4] = b"JM\x01\x00";

/// A JMOD file: a zip behind a four-byte header, its files in sections (`classes/`, `lib/`,
/// `conf/`, `legal/`...). The zip's offsets count from its own start as `jmod` writes them,
/// or from the start of the file as some JDK builds have them: the zip reader finds which.
#[derive(Debug)]
pub struct Jmod {
    zip: Zip,
}

impl Jmod {
    pub fn open(path: &Path) -> Result<Self> {
        let mut magic = [0; 4];
        let mut file = std::fs::File::open(path).map_err(|e| crate::zipfile::io_error(&e, path))?;
        std::io::Read::read_exact(&mut file, &mut magic).map_err(|_| malformed("jmod-magic"))?;
        if &magic != JMOD_MAGIC {
            return Err(malformed("jmod-magic"));
        }
        Ok(Self {
            zip: Zip::open(path)?,
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if !bytes.starts_with(JMOD_MAGIC) {
            return Err(malformed("jmod-magic"));
        }
        Ok(Self {
            zip: Zip::from_bytes(bytes.to_vec())?,
        })
    }

    pub fn entries(&self) -> &[String] {
        self.zip.names()
    }

    /// The classes and resources of the module, by their path under `classes/`.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.zip
            .names()
            .iter()
            .filter_map(|name| name.strip_prefix("classes/"))
    }

    /// The bytes of the entry `name` (`classes/java/lang/Object.class`).
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        self.zip.read(name)
    }
}
