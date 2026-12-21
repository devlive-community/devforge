//! Which files never reach a model: `.devforge/aiignore` in gitignore syntax over the defaults
//! (environment files, keys, `secrets/`), plus what Git ignores (the caller adds those rules).
//!
//! A rule is a glob over the path relative to the workspace root: `*` and `?` stay within a
//! segment, `**` spans segments, a leading `/` (or a `/` inside) anchors it at the root, a
//! trailing `/` matches directories and what they hold, `!` takes a file back. The last rule
//! matching a path decides.

/// The rules every workspace starts with.
pub const DEFAULT_RULES: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "id_rsa*",
    "id_ed25519*",
    "secrets/",
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    segments: Vec<String>,
    anchored: bool,
    directory: bool,
    negated: bool,
}

impl Rule {
    fn parse(line: &str) -> Option<Self> {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (negated, line) = match line.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, line.strip_prefix('\\').unwrap_or(line)),
        };
        let (directory, line) = match line.strip_suffix('/') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let anchored = line.starts_with('/') || line.trim_start_matches('/').contains('/');
        let line = line.trim_start_matches('/');
        if line.is_empty() {
            return None;
        }
        Some(Self {
            segments: line.split('/').map(str::to_string).collect(),
            anchored,
            directory,
            negated,
        })
    }

    /// Whether the rule covers `path` (its segments) or one of the directories holding it.
    fn covers(&self, path: &[&str]) -> bool {
        // A directory rule covers what is inside; any rule covers a matched directory's content.
        let ends = if self.directory {
            1..path.len()
        } else {
            1..path.len() + 1
        };
        ends.into_iter().any(|end| self.matches(&path[..end]))
    }

    fn matches(&self, path: &[&str]) -> bool {
        let pattern: Vec<&str> = self.segments.iter().map(String::as_str).collect();
        if self.anchored {
            segments(&pattern, path)
        } else {
            (0..path.len()).any(|start| segments(&pattern, &path[start..]))
        }
    }
}

fn segments(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| segments(rest, &path[skip..])),
        Some((first, rest)) => path.split_first().is_some_and(|(segment, tail)| {
            glob(first.as_bytes(), segment.as_bytes()) && segments(rest, tail)
        }),
    }
}

/// `*` and `?` within one segment.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((sp, st)) = star {
            p = sp + 1;
            t = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// The rules of a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignore {
    rules: Vec<Rule>,
}

impl Default for Ignore {
    fn default() -> Self {
        Self::new(DEFAULT_RULES.iter().copied())
    }
}

impl Ignore {
    /// The rules of `lines`, in order (no defaults).
    pub fn new<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            rules: lines.into_iter().filter_map(Rule::parse).collect(),
        }
    }

    /// Adds the rules of a file's text after those there are.
    pub fn add(&mut self, text: &str) {
        self.rules.extend(text.lines().filter_map(Rule::parse));
    }

    /// Whether `path` (relative to the workspace root, `/`-separated) stays on the machine.
    pub fn ignores(&self, path: &str) -> bool {
        let path: Vec<&str> = path
            .split(['/', '\\'])
            .filter(|s| !s.is_empty() && *s != ".")
            .collect();
        if path.is_empty() {
            return false;
        }
        let mut ignored = false;
        for rule in &self.rules {
            if rule.negated == ignored && rule.covers(&path) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

#[cfg(test)]
#[path = "ignore_test.rs"]
mod tests;
