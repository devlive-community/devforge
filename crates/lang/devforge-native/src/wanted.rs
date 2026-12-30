//! The version of a language a project asks for, read from the files its tools read, for the
//! `requirements` a provider of SDKs answers.
//!
//! Each plugin says which files count for its language, the strongest first, with [`pin`] for a
//! file that names one version and [`range`] for one that names those that will do; [`answer`]
//! makes the answer. What the project gets by itself is asked first: when that will do, nothing
//! is asked for, and the user's settings go on to count.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::sdk::Sdk;

/// The versions that will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// One of these, each with all of its conditions.
    any: Vec<Vec<Condition>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Condition {
    /// These numbers, whatever comes after them.
    Starts(Vec<u64>),
    AtLeast(Vec<u64>),
    Above(Vec<u64>),
    AtMost(Vec<u64>),
    Below(Vec<u64>),
}

/// What a file of the project asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub range: Range,
    /// The file, as it is shown.
    pub file: String,
    /// What it says.
    pub detail: String,
}

/// The numbers `text` starts with, up to a pre-release: `3.12.4rc1` is 3, 12, 4.
fn numbers(text: &str) -> Option<Vec<u64>> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let numbers: Option<Vec<u64>> = text[..end]
        .trim_end_matches('.')
        .split('.')
        .map(|part| part.parse().ok())
        .collect();
    numbers.filter(|numbers| !numbers.is_empty())
}

fn written(numbers: &[u64]) -> String {
    let parts: Vec<String> = numbers.iter().map(u64::to_string).collect();
    parts.join(".")
}

/// `numbers` up to `index`, that one raised.
fn next(numbers: &[u64], index: usize) -> Vec<u64> {
    let mut next: Vec<u64> = numbers.iter().copied().take(index + 1).collect();
    next.resize(index + 1, 0);
    next[index] += 1;
    next
}

fn compare(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let at = |numbers: &[u64], index: usize| numbers.get(index).copied().unwrap_or(0);
    (0..a.len().max(b.len()))
        .map(|index| at(a, index).cmp(&at(b, index)))
        .find(|order| order.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

impl Condition {
    fn meets(&self, version: &[u64]) -> bool {
        match self {
            Self::Starts(own) => own
                .iter()
                .enumerate()
                .all(|(index, number)| version.get(index).copied().unwrap_or(0) == *number),
            Self::AtLeast(own) => compare(version, own).is_ge(),
            Self::Above(own) => compare(version, own).is_gt(),
            Self::AtMost(own) => compare(version, own).is_le(),
            Self::Below(own) => compare(version, own).is_lt(),
        }
    }

    /// As the toolchains plugin reads it.
    fn text(&self) -> String {
        match self {
            Self::Starts(own) => written(own),
            Self::AtLeast(own) => format!(">={}", written(own)),
            Self::Above(own) => format!(">{}", written(own)),
            Self::AtMost(own) => format!("<={}", written(own)),
            Self::Below(own) => format!("<{}", written(own)),
        }
    }
}

/// The conditions of one word such as `>=3.8`, `^20.1` or `18.x`; none when it is not a version.
fn condition(word: &str) -> Option<Vec<Condition>> {
    let end = word
        .find(|c: char| !"<>=^~!".contains(c))
        .unwrap_or(word.len());
    let (sign, version) = word.split_at(end);
    if version == "*" || version == "x" {
        return Some(Vec::new());
    }
    let own = numbers(version)?;
    let to = |index: usize| {
        vec![
            Condition::AtLeast(own.clone()),
            Condition::Below(next(&own, index)),
        ]
    };
    Some(match sign {
        "" | "=" | "==" | "===" => vec![Condition::Starts(own)],
        ">=" => vec![Condition::AtLeast(own)],
        ">" => vec![Condition::Above(own)],
        "<=" => vec![Condition::AtMost(own)],
        "<" => vec![Condition::Below(own)],
        // One version that will not do is not worth asking for another.
        "!=" => Vec::new(),
        // Up to the next number that may break something: the first that is not zero.
        "^" => {
            let first = own.iter().position(|number| *number != 0);
            to(first.unwrap_or(own.len() - 1))
        }
        // The last number written may grow.
        "~=" | "~>" => to(own.len().saturating_sub(2)),
        "~" => to(usize::from(own.len() > 1)),
        _ => return None,
    })
}

impl Range {
    /// The range `text` names the way packages write it: `>=3.8,<4`, `^18 || ^20`, `~> 3.2`,
    /// `20.x`. None for what is no version, such as `lts/*`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut any = Vec::new();
        for alternative in text.split('|').filter(|part| !part.is_empty()) {
            let mut conditions = Vec::new();
            let mut sign = String::new();
            for word in alternative
                .split([',', ' ', '\t'])
                .filter(|w| !w.is_empty())
            {
                if word.chars().all(|c| "<>=^~!".contains(c)) {
                    sign = word.to_string();
                    continue;
                }
                conditions.extend(condition(&format!("{sign}{word}"))?);
                sign.clear();
            }
            if conditions.is_empty() {
                return None;
            }
            any.push(conditions);
        }
        (!any.is_empty()).then_some(Self { any })
    }

    /// Whether `version` will do.
    pub fn meets(&self, version: &str) -> bool {
        numbers(version).is_some_and(|version| {
            self.any
                .iter()
                .any(|all| all.iter().all(|condition| condition.meets(&version)))
        })
    }

    /// The last of the alternatives, the newest as they are written.
    fn last(&self) -> &[Condition] {
        self.any.last().map_or(&[], Vec::as_slice)
    }

    /// As the toolchains plugin reads it, which knows no alternatives.
    fn text(&self) -> String {
        let all: Vec<String> = self.last().iter().map(Condition::text).collect();
        all.join(",")
    }

    /// The lowest version named, to tell the user.
    fn lowest(&self) -> Option<String> {
        self.last().iter().find_map(|condition| match condition {
            Condition::Starts(own) | Condition::AtLeast(own) => Some(written(own)),
            _ => None,
        })
    }
}

fn wanted(file: &str, range: Range, detail: &str) -> Wanted {
    Wanted {
        range,
        file: file.to_string(),
        detail: detail.trim().to_string(),
    }
}

/// What `file` asks for that says `text`, a range of versions.
pub fn range(file: &str, text: &str) -> Option<Wanted> {
    Some(wanted(file, Range::parse(text)?, text))
}

/// What `file` asks for that says `text`, one version: any with the same first `parts` numbers,
/// since those after them change without breaking anything.
pub fn pin(file: &str, text: &str, parts: usize) -> Option<Wanted> {
    let mut own = numbers(text)?;
    own.truncate(parts);
    let range = Range {
        any: vec![vec![Condition::Starts(own)]],
    };
    Some(wanted(file, range, text))
}

/// The file `name` of `project`.
pub fn read(project: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(project.join(name)).ok()?;
    Some(text.trim_start_matches('\u{feff}').to_string())
}

/// The first line of `text` that says something.
pub fn first_line(text: &str) -> Option<&str> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .find(|line| !line.is_empty())
}

/// What the first of the files `names` pins, each with nothing but a version.
pub fn pinned(project: &Path, names: &[&str], parts: usize) -> Option<Wanted> {
    names
        .iter()
        .find_map(|name| pin(name, first_line(&read(project, name)?)?, parts))
}

/// What the file of a version manager for many languages (`.tool-versions`, `mise.toml`) pins of
/// one of `tools`, the names a language has there.
pub fn tool_versions(project: &Path, tools: &[&str], parts: usize) -> Option<Wanted> {
    const FILE: &str = ".tool-versions";
    let lines = read(project, FILE).unwrap_or_default();
    let pinned = lines.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let tool = words.next()?;
        tools
            .contains(&tool)
            .then(|| pin(FILE, words.next()?, parts))?
    });
    pinned.or_else(|| {
        ["mise.toml", ".mise.toml"].iter().find_map(|file| {
            let text = read(project, file)?;
            tools
                .iter()
                .find_map(|tool| pin(file, assigned(&text, tool)?, parts))
        })
    })
}

/// The text given to `key` on a line of its own: `key = "text"`.
pub fn assigned<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?.trim_start();
        let rest = rest.strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest[1..].split(quote).next()
    })
}

/// The version a project gets by itself: that of `default`, the registry's answer, else that of
/// `program`.
pub fn own(
    default: &Value,
    program: Option<PathBuf>,
    describe: &dyn Fn(&Path) -> Option<Sdk>,
) -> Option<String> {
    let default = default["version"].as_str().map(String::from);
    default.or_else(|| Some(describe(&program?)?.version))
}

/// The `requirements` of a project for SDKs of `kind`: what it asks for, unless the version `own`,
/// which it gets by itself, will do. `own` is answered too, to show what the project uses.
pub fn answer(kind: &str, wanted: Option<Wanted>, own: impl FnOnce() -> Option<String>) -> Value {
    let own = own();
    let unmet = wanted.filter(|w| !own.as_deref().is_some_and(|own| w.range.meets(own)));
    let requirements: Vec<Value> = unmet
        .into_iter()
        .map(|wanted| {
            json!({
                "kind": kind,
                "version": wanted.range.text(),
                "recommended": wanted.range.lowest(),
                "source": { "file": wanted.file, "detail": wanted.detail },
            })
        })
        .collect();
    json!({ "requirements": requirements, "own": own })
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
