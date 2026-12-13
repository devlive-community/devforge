//! Indexes declared without code: the files an index reads and how to pick its keys in them,
//! which the platform runs natively. A plugin declares them in its manifest; the platform
//! turns each into a [`DeclaredIndexer`].
//!
//! The files are named by globs (`*` any characters but `/`, `?` one), matched ignoring ASCII
//! case against the end of the path: `pom.xml`, `*.yml`, `META-INF/spring.factories`. The
//! keys are picked by one or more [`Extractor`]s:
//!
//! - [`Extractor::Regex`]: the text of a group (the first, if the pattern has groups, else the
//!   whole match) of every match;
//! - [`Extractor::XPath`]: values of an XML file (see [`xml`]);
//! - [`Extractor::JsonPath`]: values of a JSON or YAML file (see [`tree`]);
//! - [`Extractor::KeyPaths`]: the dotted paths of the keys of a JSON, YAML or properties file,
//!   such as `spring.datasource.url`.
//!
//! JSON, YAML and properties files are told apart by their names: `.yaml` and `.yml` are YAML,
//! `.properties` properties, any other JSON. The value of a key in a file is where it stands:
//! the byte offsets, at most [`MAX_OFFSETS`], read with [`offsets`].

mod tree;
mod xml;

use std::path::Path;

use devforge_base::{Error, Result};
use regex::bytes::Regex;

pub use self::tree::JsonPath;
pub use self::xml::XPath;
use crate::file_index::Entries;
use crate::indexes::{FileIndexer, IndexInput};
use crate::varint;

/// Offsets kept of one key in one file at most.
pub const MAX_OFFSETS: usize = 64;
/// Longer keys are left out.
pub const MAX_KEY: usize = 1024;

/// How an index picks its keys.
#[derive(Debug, Clone)]
pub enum Extractor {
    Regex { regex: Regex, group: Option<usize> },
    XPath(XPath),
    JsonPath(JsonPath),
    KeyPaths,
}

impl Extractor {
    /// The extractor of `pattern`, picking `group` (by number or name; the first group, if any,
    /// when none).
    pub fn regex(pattern: &str, group: Option<&str>) -> Result<Self> {
        let regex = Regex::new(pattern).map_err(|e| {
            Error::new("index.regex-invalid")
                .with("pattern", pattern)
                .with("reason", e.to_string())
        })?;
        let group = match group {
            None => (regex.captures_len() > 1).then_some(1),
            Some(group) => {
                let number = group
                    .parse::<usize>()
                    .ok()
                    .or_else(|| regex.capture_names().position(|name| name == Some(group)));
                match number {
                    Some(number) if number < regex.captures_len() => Some(number),
                    _ => {
                        return Err(Error::new("index.regex-group-unknown")
                            .with("pattern", pattern)
                            .with("group", group));
                    }
                }
            }
        };
        Ok(Self::Regex { regex, group })
    }

    pub fn xpath(source: &str) -> Result<Self> {
        XPath::parse(source).map(Self::XPath)
    }

    pub fn jsonpath(source: &str) -> Result<Self> {
        JsonPath::parse(source).map(Self::JsonPath)
    }
}

/// A file glob, lowercased and split into its components.
#[derive(Debug, Clone)]
struct Glob(Vec<Vec<u8>>);

impl Glob {
    fn new(source: &str) -> Self {
        Self(
            source
                .to_ascii_lowercase()
                .split('/')
                .filter(|part| !part.is_empty())
                .map(|part| part.as_bytes().to_vec())
                .collect(),
        )
    }

    /// Whether the end of `path` (its components, lowercased) matches.
    fn matches(&self, path: &[Vec<u8>]) -> bool {
        self.0.len() <= path.len()
            && self
                .0
                .iter()
                .zip(&path[path.len() - self.0.len()..])
                .all(|(glob, part)| matches_part(glob, part))
    }
}

/// Whether `name` matches `glob`, whose `*` stands for any characters and `?` for one byte.
fn matches_part(glob: &[u8], name: &[u8]) -> bool {
    let (mut g, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if g < glob.len() && (glob[g] == b'?' || glob[g] == name[n]) {
            g += 1;
            n += 1;
        } else if g < glob.len() && glob[g] == b'*' {
            star = Some((g, n));
            g += 1;
        } else if let Some((star_g, star_n)) = star {
            g = star_g + 1;
            n = star_n + 1;
            star = Some((star_g, star_n + 1));
        } else {
            return false;
        }
    }
    glob[g..].iter().all(|b| *b == b'*')
}

/// The files an index reads, by globs matched against the end of their paths (`pom.xml`,
/// `*.java`, `src/*.properties`), case aside.
#[derive(Debug, Clone)]
pub struct FileGlobs(Vec<Glob>);

impl FileGlobs {
    pub fn new(globs: &[String]) -> Self {
        Self(globs.iter().map(|g| Glob::new(g)).collect())
    }

    pub fn accepts(&self, path: &Path) -> bool {
        let parts: Vec<Vec<u8>> = path
            .components()
            .map(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .into_bytes()
            })
            .collect();
        self.0.iter().any(|glob| glob.matches(&parts))
    }
}

/// The value a key keeps of where it stands in a file: up to [`MAX_OFFSETS`] offsets, sorted,
/// as differences; [`offsets`] reads it back.
pub fn offsets_value(mut at: Vec<u32>) -> Vec<u8> {
    at.sort_unstable();
    at.dedup();
    at.truncate(MAX_OFFSETS);
    let mut value = Vec::new();
    let mut last = 0;
    for offset in at {
        varint::put(&mut value, u64::from(offset - last));
        last = offset;
    }
    value
}

/// An index declared without code.
#[derive(Debug, Clone)]
pub struct DeclaredIndexer {
    id: String,
    version: u32,
    files: FileGlobs,
    extractors: Vec<Extractor>,
}

impl DeclaredIndexer {
    /// The index `id` of the files `files` (globs) and the keys `extractors` pick. `version`
    /// should change whenever the declaration does.
    pub fn new(id: &str, version: u32, files: &[String], extractors: Vec<Extractor>) -> Self {
        Self {
            id: id.to_string(),
            version,
            files: FileGlobs::new(files),
            extractors,
        }
    }
}

impl FileIndexer for DeclaredIndexer {
    fn id(&self) -> &str {
        &self.id
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn accepts(&self, path: &Path) -> bool {
        self.files.accepts(path)
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        let mut found: std::collections::BTreeMap<Vec<u8>, Vec<u32>> = Default::default();
        let mut add = |key: &[u8], at: usize| {
            if key.is_empty() || key.len() > MAX_KEY {
                return;
            }
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            found.entry(key.to_vec()).or_default().push(at);
        };
        let content = input.content;
        let format = Format::of(input.path);
        let mut xml = None;
        let mut trees = None;
        for extractor in &self.extractors {
            match extractor {
                Extractor::Regex { regex, group } => {
                    for captures in regex.captures_iter(content) {
                        if let Some(text) = captures.get(group.unwrap_or(0)) {
                            add(text.as_bytes(), text.start());
                        }
                    }
                }
                Extractor::XPath(path) => {
                    let document = xml.get_or_insert_with(|| xml::Document::read(content));
                    for (value, at) in path.select(document) {
                        add(value.as_bytes(), at);
                    }
                }
                Extractor::JsonPath(path) => {
                    for root in trees.get_or_insert_with(|| format.read(content)).iter() {
                        for (value, at) in path.select(root) {
                            add(value.as_bytes(), at);
                        }
                    }
                }
                Extractor::KeyPaths => {
                    for root in trees.get_or_insert_with(|| format.read(content)).iter() {
                        for (key, at) in tree::key_paths(root) {
                            add(key.as_bytes(), at);
                        }
                    }
                }
            }
        }
        found
            .into_iter()
            .map(|(key, at)| (key, offsets_value(at)))
            .collect()
    }
}

/// The offsets a declared index keeps for a key in a file, from its value.
pub fn offsets(value: &[u8]) -> Vec<u32> {
    let mut reader = varint::Reader::new(value);
    let mut out = Vec::new();
    let mut last: u32 = 0;
    while reader.remaining() > 0 {
        let Ok(delta) = reader.u32_varint() else {
            break;
        };
        last = last.saturating_add(delta);
        out.push(last);
    }
    out
}

/// How a file of structured data is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Json,
    Yaml,
    Properties,
}

impl Format {
    fn of(path: &Path) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.ends_with(".yaml") || name.ends_with(".yml") {
            Self::Yaml
        } else if name.ends_with(".properties") {
            Self::Properties
        } else {
            Self::Json
        }
    }

    /// The documents of `content`.
    fn read(self, content: &[u8]) -> Vec<tree::Node> {
        match self {
            Self::Json => tree::read_json(content).into_iter().collect(),
            Self::Yaml => tree::read_yaml(content),
            Self::Properties => vec![tree::read_properties(content)],
        }
    }
}

#[cfg(test)]
#[path = "declared_test.rs"]
mod tests;
