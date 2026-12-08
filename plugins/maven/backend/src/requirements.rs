//! What Maven a project asks for, read from the files at its root.
//!
//! In the order they count (the first found is the requirement; the others only explain):
//!
//! 1. the Maven Wrapper: the version in `distributionUrl` of
//!    `.mvn/wrapper/maven-wrapper.properties`;
//! 2. version files: `.sdkmanrc` (`maven=3.9.6`), `.tool-versions` (`maven 3.9.6`) and
//!    `mise.toml` / `.mise.toml` (`[tools] maven = "3.9"`);
//! 3. `pom.xml`: the enforcer's `requireMavenVersion` or `<prerequisites><maven>`, as a lowest
//!    version;
//! 4. `pom.xml` alone: any Maven 3 or later.
//!
//! A pinned version is asked for as written (`3.9` is any 3.9.x). Each requirement carries
//! `recommended`, the version to download when no installed Maven meets it. A project that
//! names no Maven version and has no `pom.xml` asks for nothing.

use std::fs;
use std::path::Path;

use serde::Serialize;

/// Where a requirement was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Relative to the project, with `/`.
    pub file: String,
    /// What the file says, as written.
    pub detail: String,
}

/// One requirement, in the toolchains plugin's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub kind: &'static str,
    /// `3.9.6` (that version or a later build of it), `3.9` or `>=3.6.3`.
    pub version: String,
    /// The version to download when none installed meets it.
    pub recommended: String,
    pub source: Source,
}

const WRAPPER: &str = ".mvn/wrapper/maven-wrapper.properties";

/// What the project at `root` asks for, strongest first.
pub fn read(root: &Path) -> Vec<Requirement> {
    let text = |name: &str| fs::read_to_string(root.join(name)).ok();
    let mut found = Vec::new();
    if let Some((version, detail)) = text(WRAPPER).as_deref().and_then(wrapper) {
        found.push(pinned(WRAPPER, version, detail));
    }
    if let Some((version, detail)) = text(".sdkmanrc").as_deref().and_then(sdkmanrc) {
        found.push(pinned(".sdkmanrc", version, detail));
    }
    if let Some((version, detail)) = text(".tool-versions").as_deref().and_then(tool_versions) {
        found.push(pinned(".tool-versions", version, detail));
    }
    for name in ["mise.toml", ".mise.toml"] {
        if let Some((version, detail)) = text(name).as_deref().and_then(mise) {
            found.push(pinned(name, version, detail));
        }
    }
    let pom = text("pom.xml");
    if let Some((version, detail)) = pom.as_deref().and_then(pom_minimum) {
        let recommended = major(&version);
        found.push(Requirement {
            kind: "maven",
            version: format!(">={version}"),
            recommended,
            source: Source {
                file: "pom.xml".into(),
                detail,
            },
        });
    }
    if pom.is_some() && found.is_empty() {
        found.push(Requirement {
            kind: "maven",
            version: ">=3".into(),
            recommended: "3".into(),
            source: Source {
                file: "pom.xml".into(),
                detail: "pom.xml".into(),
            },
        });
    }
    found
}

fn pinned(file: &str, version: String, detail: String) -> Requirement {
    Requirement {
        kind: "maven",
        recommended: version.clone(),
        version,
        source: Source {
            file: file.to_string(),
            detail,
        },
    }
}

/// The first number of `version`.
fn major(version: &str) -> String {
    version
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
}

/// Whether `text` is a Maven version as projects pin it: `3`, `3.9`, `3.9.6`, `4.0.0-rc-4`.
fn is_version(text: &str) -> bool {
    let core = text.split('-').next().unwrap_or_default();
    !core.is_empty()
        && core
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

fn version(text: &str) -> Option<String> {
    let text = text.trim().trim_matches(|c| c == '"' || c == '\'');
    is_version(text).then(|| text.to_string())
}

/// `distributionUrl=…/apache-maven/3.9.6/apache-maven-3.9.6-bin.zip`.
pub fn wrapper(text: &str) -> Option<(String, String)> {
    let url = lines(text).find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "distributionUrl").then(|| value.trim())
    })?;
    let name = url.rsplit('/').next()?;
    let found = name
        .strip_prefix("apache-maven-")?
        .strip_suffix(".zip")
        .or_else(|| name.strip_prefix("apache-maven-")?.strip_suffix(".tar.gz"))?;
    let found = found.strip_suffix("-bin").unwrap_or(found);
    Some((version(found)?, format!("distributionUrl={url}")))
}

/// `maven=3.9.6` in `.sdkmanrc`.
pub fn sdkmanrc(text: &str) -> Option<(String, String)> {
    let value = lines(text).find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "maven").then(|| value.trim())
    })?;
    Some((version(value)?, format!("maven={value}")))
}

/// The `maven` line of `.tool-versions`; its first version counts.
pub fn tool_versions(text: &str) -> Option<(String, String)> {
    let line = lines(text).find(|line| line.split_whitespace().next() == Some("maven"))?;
    Some((version(line.split_whitespace().nth(1)?)?, line.to_string()))
}

/// `maven = "3.9"` (or `["3.9", ..]`) in the `[tools]` table of `mise.toml`.
pub fn mise(text: &str) -> Option<(String, String)> {
    let mut in_tools = false;
    for line in lines(text) {
        if line.starts_with('[') {
            in_tools = line == "[tools]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if in_tools && key.trim().trim_matches('"') == "maven" {
            let value = value.trim().trim_start_matches('[');
            let first = value.split(',').next()?.trim().trim_end_matches(']');
            return Some((
                version(first)?,
                format!("maven = {}", value.trim_end_matches(']')),
            ));
        }
    }
    None
}

/// Lines without comments (`#`) or blanks.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| !line.is_empty())
}

/// The text of the first `<tag>` element in `xml`.
fn element<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = xml[start..].find(&format!("</{tag}>"))?;
    Some(xml[start..start + end].trim())
}

/// The lowest Maven version `pom.xml` asks for: the enforcer's `requireMavenVersion`
/// (`3.6.3`, `[3.6.3,)`, `[3.6.3,4)`) or `<prerequisites><maven>`.
pub fn pom_minimum(pom: &str) -> Option<(String, String)> {
    if let Some(start) = pom.find("<requireMavenVersion>")
        && let Some(range) = element(&pom[start..], "version")
    {
        let lowest = range
            .trim_start_matches(['[', '('])
            .split(',')
            .next()
            .unwrap_or_default();
        if let Some(lowest) = version(lowest) {
            return Some((lowest, format!("requireMavenVersion {range}")));
        }
    }
    let start = pom.find("<prerequisites>")?;
    let found = element(&pom[start..], "maven")?;
    Some((version(found)?, format!("<prerequisites><maven>{found}")))
}

#[cfg(test)]
#[path = "requirements_test.rs"]
mod tests;
