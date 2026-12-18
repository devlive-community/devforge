//! Completion in `pom.xml`, the plugin's language service `pom`: the coordinates of
//! dependencies, plugins, extensions, exclusions and the parent from the artifacts the JVM
//! Repository plugin knows (the local Maven repository and the Gradle cache), and `${…}`
//! property references from the file's own properties and Maven's.
//!
//! - In `<groupId>`: the groups of the artifacts matching what is typed, or the groups of the
//!   sibling `<artifactId>` while nothing is typed.
//! - In `<artifactId>`: the artifacts of the sibling `<groupId>`, or all matching ones; one of
//!   another group fills an empty `<groupId>` too.
//! - In `<version>`: the versions of the sibling coordinates, newest first (a plugin without a
//!   group is one of `org.apache.maven.plugins`).
//!
//! Offsets are UTF-8 bytes, as the core counts them.

use serde_json::{Value, json};

/// The JVM Repository plugin's artifacts, as completion asks for them.
pub trait Repository {
    /// The artifacts matching `text`, best first: `(group, artifact, newest version)`.
    fn search(&self, text: &str) -> Vec<(String, String, String)>;
    /// The versions of `group:artifact`, newest first.
    fn versions(&self, group: &str, artifact: &str) -> Vec<String>;
}

/// The elements whose children are coordinates.
const BLOCKS: &[&str] = &["dependency", "plugin", "extension", "exclusion", "parent"];
const DEFAULT_PLUGIN_GROUP: &str = "org.apache.maven.plugins";
/// Maven's own properties offered after `${`.
const MAVEN_PROPERTIES: &[&str] = &[
    "project.groupId",
    "project.artifactId",
    "project.version",
    "project.basedir",
    "project.build.directory",
    "project.build.outputDirectory",
    "project.build.sourceEncoding",
    "project.parent.version",
    "maven.build.timestamp",
];

/// The completion answer for `text` at `offset`: `{items, incomplete}`.
pub fn complete(text: &str, offset: usize, repository: &dyn Repository) -> Value {
    let offset = floor(text, offset.min(text.len()));
    let items = property(text, offset)
        .or_else(|| coordinate(text, offset, repository))
        .unwrap_or_default();
    json!({ "items": items, "incomplete": true })
}

fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '-' | '_')
}

/// After `${`: the file's properties and Maven's.
fn property(text: &str, offset: usize) -> Option<Vec<Value>> {
    let before = &text[..offset];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| !is_name(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    if !before[..start].ends_with("${") {
        return None;
    }
    let end = offset
        + text[offset..]
            .find(|c: char| !is_name(c))
            .unwrap_or(text.len() - offset);
    let closed = text[end..].starts_with('}');
    let mut names = declared_properties(text);
    names.extend(MAVEN_PROPERTIES.iter().map(|p| p.to_string()));
    let mut seen = std::collections::BTreeSet::new();
    Some(
        names
            .into_iter()
            .filter(|name| seen.insert(name.clone()))
            .map(|name| {
                let insert = if closed { name.clone() } else { format!("{name}}}") };
                json!({ "label": name, "kind": "property", "insert": insert, "start": start, "end": end })
            })
            .collect(),
    )
}

/// The names of the children of `<properties>`.
fn declared_properties(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("<properties>") {
        let body = &rest[open + "<properties>".len()..];
        let close = body.find("</properties>").unwrap_or(body.len());
        let mut inner = &body[..close];
        while let Some(at) = inner.find('<') {
            inner = &inner[at + 1..];
            let name: String = inner.chars().take_while(|c| is_name(*c)).collect();
            if !name.is_empty() && !inner.starts_with('/') && !inner.starts_with('!') {
                names.push(name);
            }
        }
        rest = &body[close..];
    }
    names
}

/// The element whose text `offset` is in: its name and where its text starts and ends.
fn element_at(text: &str, offset: usize) -> Option<(&str, usize, usize)> {
    let open = text[..offset].rfind('<')?;
    let tag = &text[open + 1..offset];
    let close = tag.find('>')?;
    let name = &tag[..close];
    if name.is_empty() || !name.chars().all(is_name) {
        return None;
    }
    let start = open + 1 + close + 1;
    let after = &text[offset..];
    let end = match after.find('<') {
        Some(at) if !after[..at].contains('\n') => offset + at,
        _ => offset,
    };
    Some((name, start, end))
}

/// The coordinates block around `offset`: its kind and its text without nested blocks.
fn block_at(text: &str, offset: usize) -> Option<(&'static str, String, usize)> {
    let mut best: Option<(&'static str, usize)> = None;
    for kind in BLOCKS {
        let open = format!("<{kind}>");
        let close = format!("</{kind}>");
        if let Some(at) = text[..offset].rfind(&open)
            && !text[at..offset].contains(&close)
            && best.is_none_or(|(_, b)| at > b)
        {
            best = Some((kind, at));
        }
    }
    let (kind, at) = best?;
    let close = format!("</{kind}>");
    let end = text[offset..]
        .find(&close)
        .map_or(text.len(), |e| offset + e);
    let mut body = text[at..end].to_string();
    // Coordinates of nested exclusions are not the block's own.
    while let Some(start) = body.find("<exclusions>") {
        let stop = body[start..]
            .find("</exclusions>")
            .map_or(body.len(), |e| start + e + "</exclusions>".len());
        body.replace_range(start..stop, "");
    }
    Some((kind, body, at))
}

/// The text of the child `name` of a block's body: `Some("")` when it is there but empty.
fn child(body: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let at = body.find(&open)? + open.len();
    let end = body[at..].find('<').map_or(body.len(), |e| at + e);
    Some(body[at..end].trim().to_string())
}

fn coordinate(text: &str, offset: usize, repository: &dyn Repository) -> Option<Vec<Value>> {
    let (element, start, end) = element_at(text, offset)?;
    let (kind, body, block_start) = block_at(text, offset)?;
    let typed = text[start..offset].trim();
    let group = child(&body, "groupId").filter(|g| !g.is_empty() && element != "groupId");
    let artifact = child(&body, "artifactId").filter(|a| !a.is_empty() && element != "artifactId");
    let range = |label: &str, kind: &str, detail: Option<String>| {
        json!({ "label": label, "kind": kind, "detail": detail, "insert": label, "start": start,
                "end": end, "filter": label })
    };
    let items = match element {
        "groupId" => {
            let query = if typed.is_empty() {
                artifact.clone()?
            } else {
                typed.to_string()
            };
            let mut groups: Vec<String> = Vec::new();
            for (g, a, _) in repository.search(&query) {
                let fits = if typed.is_empty() {
                    artifact.as_deref() == Some(a.as_str())
                } else {
                    g.to_lowercase().contains(&typed.to_lowercase())
                };
                if fits && !groups.contains(&g) {
                    groups.push(g);
                }
            }
            groups.iter().map(|g| range(g, "module", None)).collect()
        }
        "artifactId" => {
            let query = format!("{} {typed}", group.as_deref().unwrap_or_default());
            let empty_group = body.contains("<groupId></groupId>");
            repository
                .search(query.trim())
                .into_iter()
                .filter(|(g, a, _)| {
                    group.as_deref().is_none_or(|group| group == g)
                        && (typed.is_empty() || a.to_lowercase().contains(&typed.to_lowercase()))
                })
                .map(|(g, a, version)| {
                    let mut item = range(&a, "module", Some(format!("{g} · {version}")));
                    if group.is_none() && empty_group {
                        let at = block_start
                            + text[block_start..].find("<groupId></groupId>").unwrap_or(0)
                            + "<groupId>".len();
                        item["edits"] = json!([{ "start": at, "end": at, "insert": g }]);
                    }
                    item
                })
                .collect()
        }
        "version" => {
            let artifact = artifact?;
            let group = match group {
                Some(group) => group,
                None if kind == "plugin" => DEFAULT_PLUGIN_GROUP.to_string(),
                None => return None,
            };
            repository
                .versions(&group, &artifact)
                .into_iter()
                .enumerate()
                .map(|(i, version)| {
                    let mut item = range(&version, "value", None);
                    item["sort"] = json!(format!("{i:05}"));
                    item
                })
                .collect()
        }
        _ => return None,
    };
    Some(items)
}

#[cfg(test)]
#[path = "completion_test.rs"]
mod tests;
