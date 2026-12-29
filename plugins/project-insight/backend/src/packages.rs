//! Which packages of Java and Kotlin sources use each other, by their imports, and the groups
//! that depend on themselves in a circle.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Whether `name` is a source looked at.
pub fn is_source(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e == "java" || e == "kt")
}

/// Whether the file at `path`, relative to the project, is one of tests.
pub fn is_test(path: &Path) -> bool {
    let folders: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    folders
        .windows(2)
        .any(|two| two[0] == "src" && two[1].to_lowercase().contains("test"))
}

/// What a source says at its top.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub path: PathBuf,
    pub package: String,
    /// What it imports and the line it does so on, from 0.
    pub imports: Vec<(String, usize)>,
}

/// Reads the package and the imports of `text`.
pub fn read(path: &Path, text: &str) -> Source {
    let mut source = Source {
        path: path.to_path_buf(),
        ..Source::default()
    };
    let mut comment = false;
    for (at, line) in text.lines().enumerate() {
        let mut line = line.trim();
        if comment {
            let Some((_, rest)) = line.split_once("*/") else {
                continue;
            };
            line = rest.trim();
            comment = false;
        }
        while let Some(rest) = line.strip_prefix("/*") {
            if let Some((_, after)) = rest.split_once("*/") {
                line = after.trim();
            } else {
                comment = true;
                line = "";
            }
        }
        let words = line.split("//").next().unwrap_or_default();
        for statement in words.split(';') {
            let mut words = statement.split_whitespace();
            match (words.next(), words.next(), words.next()) {
                (Some("package"), Some(name), _) => source.package = name.to_string(),
                (Some("import"), Some("static"), Some(name)) | (Some("import"), Some(name), _) => {
                    source.imports.push((name.to_string(), at));
                }
                _ => {}
            }
        }
        // Nothing is imported once a type begins.
        if words.contains('{') {
            break;
        }
    }
    source
}

/// The package of `known` that `import` names something of: the longest it begins with.
fn package_of<'a>(import: &str, known: &'a BTreeSet<&str>) -> Option<&'a str> {
    let mut name = import;
    while let Some((shorter, _)) = name.rsplit_once('.') {
        if let Some(found) = known.get(shorter) {
            return Some(found);
        }
        name = shorter;
    }
    None
}

/// One package uses another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Use {
    pub from: String,
    pub to: String,
    pub count: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub packages: Vec<Package>,
    pub uses: Vec<Use>,
    /// Groups of packages that all reach each other; the largest first.
    pub cycles: Vec<Vec<String>>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Package {
    pub name: String,
    pub files: usize,
}

/// A line where a package uses another.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub path: PathBuf,
    pub line: usize,
    pub text: String,
}

fn known(sources: &[Source]) -> BTreeSet<&str> {
    sources
        .iter()
        .map(|source| source.package.as_str())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The lines where the package `from` uses `to`.
pub fn places(sources: &[Source], from: &str, to: &str) -> Vec<Place> {
    let known = known(sources);
    let mut found = Vec::new();
    for source in sources.iter().filter(|source| source.package == from) {
        for (import, line) in &source.imports {
            if package_of(import, &known) == Some(to) {
                found.push(Place {
                    path: source.path.clone(),
                    line: *line,
                    text: import.clone(),
                });
            }
        }
    }
    found
}

pub fn report(sources: &[Source]) -> Report {
    let known = known(sources);
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut uses: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for source in sources.iter().filter(|source| !source.package.is_empty()) {
        *files.entry(&source.package).or_default() += 1;
        for (import, _) in &source.imports {
            if let Some(to) = package_of(import, &known).filter(|to| *to != source.package) {
                *uses.entry((&source.package, to)).or_default() += 1;
            }
        }
    }
    Report {
        cycles: cycles(&uses.keys().copied().collect::<Vec<_>>()),
        packages: files
            .into_iter()
            .map(|(name, files)| Package {
                name: name.to_string(),
                files,
            })
            .collect(),
        uses: uses
            .into_iter()
            .map(|((from, to), count)| Use {
                from: from.to_string(),
                to: to.to_string(),
                count,
            })
            .collect(),
    }
}

/// The names reached from `start` over `next`, those done first being last. Without recursion:
/// a chain can be as long as there are packages.
fn visit<'a>(
    start: &'a str,
    next: &BTreeMap<&'a str, Vec<&'a str>>,
    seen: &mut BTreeSet<&'a str>,
) -> Vec<&'a str> {
    let mut done = Vec::new();
    let mut open = vec![(start, 0)];
    if !seen.insert(start) {
        return done;
    }
    while let Some((name, at)) = open.pop() {
        match next.get(name).and_then(|all| all.get(at)) {
            Some(other) => {
                open.push((name, at + 1));
                if seen.insert(other) {
                    open.push((other, 0));
                }
            }
            None => done.push(name),
        }
    }
    done
}

/// The groups of names that all reach each other over `edges` (Kosaraju's way).
fn cycles(edges: &[(&str, &str)]) -> Vec<Vec<String>> {
    let (mut ahead, mut back) = (
        BTreeMap::<&str, Vec<&str>>::new(),
        BTreeMap::<&str, Vec<&str>>::new(),
    );
    for (from, to) in edges {
        ahead.entry(from).or_default().push(to);
        back.entry(to).or_default().push(from);
    }
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for name in ahead.keys() {
        order.extend(visit(name, &ahead, &mut seen));
    }
    let mut taken = BTreeSet::new();
    let mut found = Vec::new();
    for name in order.into_iter().rev() {
        let mut group: Vec<String> = visit(name, &back, &mut taken)
            .into_iter()
            .map(str::to_string)
            .collect();
        if group.len() > 1 {
            group.sort();
            found.push(group);
        }
    }
    found.sort_by_key(|group| (std::cmp::Reverse(group.len()), group.clone()));
    found
}

#[cfg(test)]
#[path = "packages_test.rs"]
mod tests;
