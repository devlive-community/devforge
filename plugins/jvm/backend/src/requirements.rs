//! What JDK a project asks for, read from the files at its root.
//!
//! In the order they count (the first found is the requirement; the others only explain):
//!
//! 1. version files: `.sdkmanrc` (`java=21.0.2-tem`), `.java-version` (`21`, `1.8`,
//!    `temurin-17.0.9`), `.tool-versions` (`java temurin-21.0.2+13.0.LTS`) and `mise.toml` /
//!    `.mise.toml` (`[tools] java = "21"`): the major version, with the vendor they name as a
//!    preference;
//! 2. a Gradle toolchain: `JavaLanguageVersion.of(21)` or `jvmToolchain(21)` in
//!    `build.gradle(.kts)`: that major version;
//! 3. language levels: `maven.compiler.release` / `source` / `target`, `java.version`, the
//!    compiler plugin's `<release>` / `<source>` and the enforcer's `requireJavaVersion` in
//!    `pom.xml`; `sourceCompatibility` / `targetCompatibility` in `build.gradle(.kts)`: at
//!    least the highest of them.
//!
//! Only the major version is asked for: a project pinned to `21.0.2` builds with any JDK 21.
//! `1.8` is 8. Each requirement carries `recommended`, the major version to download when no
//! installed JDK meets it.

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
    /// `21` (any 21) or `>=17`.
    pub version: String,
    /// A vendor the project names, preferred but not required.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferred_vendor: Option<String>,
    /// The major version to download when none installed meets it.
    pub recommended: String,
    pub source: Source,
}

/// What the project at `root` asks for, strongest first.
pub fn read(root: &Path) -> Vec<Requirement> {
    let text = |name: &str| fs::read_to_string(root.join(name)).ok();
    let mut found = Vec::new();
    if let Some(sdkman) = text(".sdkmanrc").as_deref().and_then(sdkmanrc) {
        found.push(exact(".sdkmanrc", sdkman));
    }
    if let Some(version) = text(".java-version").as_deref().and_then(java_version) {
        found.push(exact(".java-version", version));
    }
    if let Some(version) = text(".tool-versions").as_deref().and_then(tool_versions) {
        found.push(exact(".tool-versions", version));
    }
    for name in ["mise.toml", ".mise.toml"] {
        if let Some(version) = text(name).as_deref().and_then(mise) {
            found.push(exact(name, version));
        }
    }
    let gradle = ["build.gradle.kts", "build.gradle"]
        .into_iter()
        .find_map(|name| text(name).map(|body| (name, body)));
    if let Some((name, body)) = &gradle
        && let Some((major, detail)) = gradle_toolchain(body)
    {
        found.push(Requirement {
            kind: "jdk",
            version: major.to_string(),
            preferred_vendor: None,
            recommended: major.to_string(),
            source: Source {
                file: (*name).to_string(),
                detail,
            },
        });
    }
    if let Some(pom) = text("pom.xml")
        && let Some((major, detail)) = pom_level(&pom)
    {
        found.push(at_least("pom.xml", major, detail));
    }
    if let Some((name, body)) = &gradle
        && let Some((major, detail)) = gradle_level(body)
    {
        found.push(at_least(name, major, detail));
    }
    found
}

/// A version file's request: the major version, the vendor it names, what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub major: u32,
    pub vendor: Option<String>,
    pub detail: String,
}

fn exact(file: &str, pinned: Pinned) -> Requirement {
    Requirement {
        kind: "jdk",
        version: pinned.major.to_string(),
        preferred_vendor: pinned.vendor,
        recommended: pinned.major.to_string(),
        source: Source {
            file: file.to_string(),
            detail: pinned.detail,
        },
    }
}

fn at_least(file: &str, major: u32, detail: String) -> Requirement {
    Requirement {
        kind: "jdk",
        version: format!(">={major}"),
        preferred_vendor: None,
        recommended: major.to_string(),
        source: Source {
            file: file.to_string(),
            detail,
        },
    }
}

/// The major Java version `text` starts with: `21.0.2` → 21, `1.8.0_392` → 8, `17` → 17.
pub fn major(text: &str) -> Option<u32> {
    let text = text.trim().trim_matches(|c| c == '"' || c == '\'');
    let digits = |s: &str| -> Option<u32> {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        s[..end].parse().ok()
    };
    let first = digits(text)?;
    if first == 1 {
        let rest = text.strip_prefix("1.")?;
        return digits(rest).filter(|n| (2..=8).contains(n));
    }
    (5..=99).contains(&first).then_some(first)
}

/// `vendor-version` as asdf, mise and jenv write it: `temurin-21.0.2+13.0.LTS`, `openjdk-21`,
/// or a bare version.
fn vendor_and_version(text: &str) -> Option<Pinned> {
    let text = text.trim();
    if let Some(major) = major(text) {
        return Some(Pinned {
            major,
            vendor: None,
            detail: text.to_string(),
        });
    }
    let split = text
        .char_indices()
        .find(|&(i, c)| c == '-' && text[i + 1..].starts_with(|n: char| n.is_ascii_digit()))?;
    let (vendor, version) = (&text[..split.0], &text[split.0 + 1..]);
    Some(Pinned {
        major: major(version)?,
        vendor: vendor_id(vendor),
        detail: text.to_string(),
    })
}

/// Our vendor id for what version managers call a vendor; `None` if unknown.
pub fn vendor_id(name: &str) -> Option<String> {
    let id = match name.to_ascii_lowercase().as_str() {
        "tem" | "temurin" | "adoptopenjdk" | "adoptium" => "temurin",
        "zulu" | "azul" => "zulu",
        "amzn" | "corretto" => "corretto",
        "librca" | "liberica" | "nik" => "liberica",
        "ms" | "microsoft" => "microsoft",
        "sapmchn" | "sapmachine" => "sapmachine",
        "sem" | "semeru" | "semeru-openj9" => "semeru",
        "oracle" => "oracle",
        "open" | "openjdk" => "oracle-openjdk",
        "graalce" | "graalvm-community" | "graalvm-ce" => "graalvm-ce",
        "graal" | "graalvm" | "oracle-graalvm" => "oracle-graalvm",
        _ => return None,
    };
    Some(id.to_string())
}

/// `java=21.0.2-tem` in `.sdkmanrc`.
pub fn sdkmanrc(text: &str) -> Option<Pinned> {
    let value = lines(text).find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "java").then(|| value.trim())
    })?;
    let (version, vendor) = match value.rsplit_once('-') {
        Some((version, vendor)) => (version, vendor_id(vendor)),
        None => (value, None),
    };
    Some(Pinned {
        major: major(version)?,
        vendor,
        detail: format!("java={value}"),
    })
}

/// The first line of `.java-version`.
pub fn java_version(text: &str) -> Option<Pinned> {
    vendor_and_version(lines(text).next()?)
}

/// The `java` line of `.tool-versions`; its first version counts.
pub fn tool_versions(text: &str) -> Option<Pinned> {
    let line = lines(text).find(|line| line.split_whitespace().next() == Some("java"))?;
    let first = line.split_whitespace().nth(1)?;
    let pinned = vendor_and_version(first)?;
    Some(Pinned {
        detail: line.to_string(),
        ..pinned
    })
}

/// `java = "21"` (or `["21", ..]`) in the `[tools]` table of `mise.toml`.
pub fn mise(text: &str) -> Option<Pinned> {
    let mut in_tools = false;
    for line in lines(text) {
        if line.starts_with('[') {
            in_tools = line == "[tools]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if in_tools && key.trim().trim_matches('"') == "java" {
            let value = value.trim().trim_start_matches('[');
            let first = value
                .split(',')
                .next()?
                .trim()
                .trim_matches(|c| c == '"' || c == '\'' || c == ']');
            let pinned = vendor_and_version(first)?;
            return Some(Pinned {
                detail: format!("java = {}", value.trim_end_matches(']')),
                ..pinned
            });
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

/// `JavaLanguageVersion.of(21)` or `jvmToolchain(21)`.
pub fn gradle_toolchain(build: &str) -> Option<(u32, String)> {
    for call in ["JavaLanguageVersion.of(", "jvmToolchain("] {
        if let Some(start) = build.find(call) {
            let rest = &build[start + call.len()..];
            let inside = &rest[..rest.find(')')?];
            let major = major(inside)?;
            return Some((major, format!("{call}{})", inside.trim())));
        }
    }
    None
}

/// The highest `sourceCompatibility` / `targetCompatibility` of a Gradle build.
pub fn gradle_level(build: &str) -> Option<(u32, String)> {
    let mut best: Option<(u32, String)> = None;
    for line in build.lines().map(str::trim) {
        for key in ["sourceCompatibility", "targetCompatibility"] {
            let Some(rest) = line.strip_prefix(key) else {
                continue;
            };
            let value = rest.trim_start().trim_start_matches('=').trim();
            let value = value
                .strip_prefix("JavaVersion.VERSION_")
                .map_or(value.to_string(), |v| v.replace('_', "."));
            let value = value.trim_matches(|c| c == '"' || c == '\'').to_string();
            if let Some(major) = major(&value)
                && best.as_ref().is_none_or(|(old, _)| major > *old)
            {
                best = Some((major, line.to_string()));
            }
        }
    }
    best
}

/// The highest Java level a `pom.xml` asks for.
pub fn pom_level(pom: &str) -> Option<(u32, String)> {
    let pom = without_comments(pom);
    let resolve = |value: &str| -> Option<String> {
        let value = value.trim();
        match value.strip_prefix("${").and_then(|v| v.strip_suffix('}')) {
            Some(name) => tag(&pom, name).map(|v| v.trim().to_string()),
            None => Some(value.to_string()),
        }
    };
    let mut best: Option<(u32, String)> = None;
    let mut consider = |name: &str, value: Option<&str>| {
        let Some(value) = value.and_then(resolve) else {
            return;
        };
        if let Some(major) = major(&value)
            && best.as_ref().is_none_or(|(old, _)| major > *old)
        {
            best = Some((major, format!("<{name}>{value}</{name}>")));
        }
    };
    for name in [
        "maven.compiler.release",
        "maven.compiler.source",
        "maven.compiler.target",
        "java.version",
    ] {
        consider(name, tag(&pom, name));
    }
    if let Some(start) = pom.find("<artifactId>maven-compiler-plugin</artifactId>") {
        let plugin = &pom[start
            ..pom[start..]
                .find("</plugin>")
                .map_or(pom.len(), |end| start + end)];
        for name in ["release", "source", "target"] {
            consider(name, tag(plugin, name));
        }
    }
    if let Some(start) = pom.find("<requireJavaVersion>") {
        let rule = &pom[start..];
        // `[17,)`, `[17,21)` or `17`: its lower bound.
        let version = tag(rule, "version").map(|v| {
            v.trim()
                .trim_start_matches(['[', '('])
                .split(',')
                .next()
                .unwrap_or_default()
                .to_string()
        });
        consider("requireJavaVersion", version.as_deref());
    }
    best
}

/// The text of the first `<name>…</name>` in `xml`.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))?;
    Some(&xml[start..start + end])
}

fn without_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
#[path = "requirements_test.rs"]
mod tests;
