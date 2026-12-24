//! Changing a POM in its text: where it declares versions, for bringing them up to date, and
//! leaving a dependency's own dependency out with an `<exclusion>`.

use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

/// An element and where it is in the text, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Node {
    name: String,
    whole: Range<usize>,
    /// Between its tags; empty for one closed at once.
    inner: Range<usize>,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The text of the child `name` without the space around it, and where it is.
    fn value<'a>(&self, text: &'a str, name: &str) -> Option<(&'a str, Range<usize>)> {
        let inner = self.child(name)?.inner.clone();
        let raw = &text[inner.clone()];
        let value = raw.trim();
        let start = inner.start + (raw.len() - raw.trim_start().len());
        (!value.is_empty() && !value.contains('<')).then(|| (value, start..start + value.len()))
    }

    fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Node)) {
        visit(self);
        for child in &self.children {
            child.walk(visit);
        }
    }
}

/// The root element of `text`; none when its elements are not closed as they were opened.
fn scan(text: &str) -> Option<Node> {
    let mut open: Vec<Node> = Vec::new();
    let mut at = 0;
    loop {
        at += text[at..].find('<')?;
        let rest = &text[at..];
        let skipped = [
            ("<!--", "-->"),
            ("<![CDATA[", "]]>"),
            ("<?", "?>"),
            ("<!", ">"),
        ]
        .into_iter()
        .find(|(start, _)| rest.starts_with(start));
        if let Some((_, end)) = skipped {
            at += rest.find(end)? + end.len();
            continue;
        }
        let end = at + rest.find('>')? + 1;
        let tag = &text[at + 1..end - 1];
        let done = if let Some(name) = tag.strip_prefix('/') {
            let mut node = open.pop().filter(|node| node.name == name.trim())?;
            node.inner.end = at;
            node.whole.end = end;
            Some(node)
        } else {
            let name = tag.split([' ', '\t', '\r', '\n', '/']).next()?.to_string();
            let node = Node {
                name,
                whole: at..end,
                inner: end..end,
                children: Vec::new(),
            };
            if tag.ends_with('/') {
                Some(node)
            } else {
                open.push(node);
                None
            }
        };
        if let Some(node) = done {
            match open.last_mut() {
                Some(parent) => parent.children.push(node),
                None => return Some(node),
            }
        }
        at = end;
    }
}

/// A version a POM names, with what it is the version of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub place: Range<usize>,
}

/// The versions of the parent, the dependencies and the plugins the POM `text` declares,
/// properties as they are written.
pub fn versions(text: &str) -> Vec<Declared> {
    let mut found = Vec::new();
    let Some(root) = scan(text) else {
        return found;
    };
    root.walk(&mut |node| {
        if !matches!(node.name.as_str(), "parent" | "dependency" | "plugin") {
            return;
        }
        let own = (node.name == "plugin").then_some("org.apache.maven.plugins");
        let group = node.value(text, "groupId").map(|(group, _)| group).or(own);
        let artifact = node.value(text, "artifactId").map(|(artifact, _)| artifact);
        let version = node.value(text, "version");
        if let (Some(group), Some(artifact), Some((version, place))) = (group, artifact, version) {
            found.push(Declared {
                group: group.into(),
                artifact: artifact.into(),
                version: version.into(),
                place,
            });
        }
    });
    found
}

/// The name in `${name}`.
pub fn property_name(version: &str) -> Option<&str> {
    version.strip_prefix("${")?.strip_suffix('}')
}

/// Where the POM `text` gives the property `name`, and its value.
pub fn property(text: &str, name: &str) -> Option<(String, Range<usize>)> {
    let root = scan(text)?;
    let (value, place) = root.child("properties")?.value(text, name)?;
    Some((value.to_string(), place))
}

/// The POM the one at `path` inherits from, by its `relativePath`; none without a parent.
pub fn parent(path: &Path, text: &str) -> Option<PathBuf> {
    let root = scan(text)?;
    let parent = root.child("parent")?;
    let relative = match parent.child("relativePath") {
        // An empty one says that the parent is not among the project's files.
        Some(_) => parent.value(text, "relativePath")?.0,
        None => "../pom.xml",
    };
    let mut found = path.parent()?.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::ParentDir => {
                found.pop();
            }
            Component::Normal(name) => found.push(name),
            _ => {}
        }
    }
    if found.extension().is_none_or(|e| e != "xml") {
        found.push("pom.xml");
    }
    Some(found)
}

/// Text put into a POM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Insertion {
    pub at: usize,
    pub text: String,
}

/// The spaces a line starts with, up to `at` on it.
fn indent(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |n| n + 1)..at];
    &line[..line.len() - line.trim_start().len()]
}

/// Leaves `group:artifact` out of what the dependency `from` of the POM `text` brings; none
/// when the POM does not declare that dependency.
pub fn exclude(text: &str, from: (&str, &str), group: &str, artifact: &str) -> Option<Insertion> {
    let root = scan(text)?;
    let mut dependencies: Vec<&Node> = Vec::new();
    let profiles = root.child("profiles").into_iter().flat_map(|p| &p.children);
    for holder in std::iter::once(&root).chain(profiles) {
        dependencies.extend(
            holder
                .child("dependencies")
                .into_iter()
                .flat_map(|d| &d.children),
        );
    }
    let dependency = dependencies.into_iter().find(|node| {
        let is = |name: &str, wanted: &str| {
            node.value(text, name)
                .is_some_and(|(value, _)| value == wanted || value.contains("${"))
        };
        is("artifactId", from.1) && is("groupId", from.0)
    })?;
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let outer = indent(text, dependency.whole.start);
    let first = dependency.children.first()?;
    let inner = indent(text, first.whole.start);
    let step = inner
        .strip_prefix(outer)
        .filter(|s| !s.is_empty())
        .unwrap_or("    ");
    let base = format!("{line_end}{outer}{step}");
    let exclusion = format!(
        "{base}{step}<exclusion>{base}{step}{step}<groupId>{group}</groupId>{base}{step}{step}<artifactId>{artifact}</artifactId>{base}{step}</exclusion>"
    );
    let last = dependency.children.last()?;
    Some(match dependency.child("exclusions") {
        Some(there) if !there.children.is_empty() => Insertion {
            at: there.children.last()?.whole.end,
            text: exclusion,
        },
        Some(there) if there.whole.end > there.inner.end => Insertion {
            at: there.inner.start,
            text: format!("{exclusion}{base}"),
        },
        _ => Insertion {
            at: last.whole.end,
            text: format!("{base}<exclusions>{exclusion}{base}</exclusions>"),
        },
    })
}

#[cfg(test)]
#[path = "declared_test.rs"]
mod tests;
