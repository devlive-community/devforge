//! A look at a commit before it is made: whether its message is written as the user wants, and
//! whether what it adds looks like a password, a key or a token. The window shows what is
//! found, and the user decides.

use std::path::Path;
use std::sync::LazyLock;

use devforge_base::{Error, Result};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use crate::git::Git;
use crate::ops::{CommitArgs, chosen, commit_paths, status, text_of};
use crate::repos::file_in;
use crate::status::{Change, Kind};

/// The settings: how messages are written (`none`, `conventional` or `pattern`), the regular
/// expression of the last, the most characters of a first line (0 for any number), and whether
/// to look for secrets.
pub const SETTINGS: [&str; 4] = [
    "git.messageRule",
    "git.messagePattern",
    "git.subjectLength",
    "git.findSecrets",
];

/// The most places shown.
const MAX_FOUND: usize = 100;
/// How many files git is asked about at once: a command line has an end.
const AT_ONCE: usize = 200;
/// A longer line is data rather than something typed.
const MAX_LINE: usize = 2000;

/// What the user wants of commits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub conventional: bool,
    pub pattern: Option<String>,
    /// The most characters of the first line; 0 for any number.
    pub subject: usize,
    pub secrets: bool,
}

impl Rules {
    /// The rules of the values of [`SETTINGS`], in their order.
    pub fn from_values(values: [Option<Value>; 4]) -> Self {
        let [rule, pattern, subject, secrets] = values;
        let rule = rule.as_ref().and_then(Value::as_str).unwrap_or_default();
        let pattern = pattern.as_ref().and_then(Value::as_str);
        Self {
            conventional: rule == "conventional",
            pattern: pattern
                .filter(|text| rule == "pattern" && !text.is_empty())
                .map(str::to_string),
            subject: subject
                .as_ref()
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0),
            secrets: secrets.as_ref().and_then(Value::as_bool).unwrap_or(true),
        }
    }
}

/// Something that looks like a secret: `kind` a message of the plugin (`review.secret.<kind>`).
/// The secret itself is not repeated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub path: String,
    /// From 1; none when it is the file as a whole.
    pub line: Option<usize>,
    pub kind: &'static str,
}

fn compiled(source: &str) -> Regex {
    #[allow(clippy::expect_used)]
    Regex::new(source).expect("a valid pattern")
}

static CONVENTIONAL: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"^[a-z][a-z0-9-]*(\([^()\s][^()]*\))?!?: \S"));

/// Keys that say what they are by how they begin.
static KNOWN: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("private-key", r"-----BEGIN (?:[A-Z]+ )*PRIVATE KEY"),
        ("aws", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        (
            "github",
            r"\b(?:gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{60})",
        ),
        ("gitlab", r"\bglpat-[A-Za-z0-9_-]{20}"),
        ("slack", r"\bxox[abprs]-[A-Za-z0-9-]{10}"),
        ("google", r"\bAIza[0-9A-Za-z_-]{35}"),
        ("stripe", r"\b[rs]k_live_[0-9A-Za-z]{16}"),
        ("ai", r"\bsk-(?:ant-|proj-)[A-Za-z0-9_-]{20}"),
    ]
    .into_iter()
    .map(|(kind, source)| (kind, compiled(source)))
    .collect()
});

/// A value given to a name that says it is secret.
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r#"(?i)(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)["']?\s*(?::=|=>|[:=])\s*["']([^"'\s]{16,})["']"#,
    )
});

/// Whether `value` looks made by a machine rather than a placeholder or a name.
fn random(value: &str) -> bool {
    let lower = value.to_lowercase();
    let placeholder = [
        "example", "changeme", "xxxx", "your", "test", "dummy", "${", "{{", "<",
    ];
    let has = |test: fn(char) -> bool| value.chars().any(test);
    has(|c| c.is_ascii_digit())
        && has(|c| c.is_ascii_alphabetic())
        && !placeholder.iter().any(|word| lower.contains(word))
}

/// What `line` holds, as the kind of a [`Found`].
pub fn secret_in(line: &str) -> Option<&'static str> {
    if line.len() > MAX_LINE || line.contains("gitleaks:allow") {
        return None;
    }
    if let Some((kind, _)) = KNOWN.iter().find(|(_, pattern)| pattern.is_match(line)) {
        return Some(kind);
    }
    let named = NAMED.captures_iter(line).any(|found| random(&found[1]));
    named.then_some("named")
}

/// Whether files called so are for one's own machine only.
pub fn secret_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let environment = name == ".env"
        || name.strip_prefix(".env.").is_some_and(|rest| {
            !["example", "sample", "template", "dist", "defaults", "test"].contains(&rest)
        });
    environment
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].contains(&name)
        || [".p12", ".pfx"].iter().any(|end| name.ends_with(end))
}

/// The lines a unified diff without context adds, with their files and numbers.
fn added(diff: &str) -> Vec<(&str, usize, &str)> {
    let mut out = Vec::new();
    let mut path = "";
    let mut line = 0;
    let mut left = 0;
    for row in diff.lines() {
        if left == 0 {
            if let Some(name) = row.strip_prefix("+++ ") {
                // A name with a space ends with a tab.
                let name = name.trim_end_matches('\t');
                path = name.strip_prefix("b/").unwrap_or(name);
            } else if let Some(hunk) = row.strip_prefix("@@ ") {
                let place = hunk.split(' ').find_map(|word| word.strip_prefix('+'));
                let (from, count) = place.map_or(("0", "0"), |place| {
                    place.split_once(',').unwrap_or((place, "1"))
                });
                line = from.parse().unwrap_or(0);
                left = count.parse().unwrap_or(0);
            }
            continue;
        }
        if let Some(text) = row.strip_prefix('+') {
            out.push((path, line, text));
            line += 1;
            left -= 1;
        }
    }
    out
}

/// What the commit of `changes` adds that looks like a secret.
fn secrets(git: &Git, root: &Path, changes: &[&Change]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    let mut look = |path: &str, line: usize, text: &str| {
        if let Some(kind) = secret_in(text) {
            found.push(Found {
                path: path.to_string(),
                line: Some(line),
                kind,
            });
        }
    };
    let (new, tracked): (Vec<&Change>, Vec<&Change>) = changes
        .iter()
        .copied()
        .partition(|change| change.kind == Kind::Untracked);
    let has_head = git
        .run(root, &["rev-parse", "--verify", "-q", "HEAD"], None)
        .is_ok();
    for some in tracked.chunks(AT_ONCE) {
        let paths = commit_paths(some);
        let mut args = vec![
            "-c",
            "core.quotepath=off",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--unified=0",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            if has_head { "HEAD" } else { "--cached" },
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        for (path, line, text) in added(&git.text(root, &args, None)?) {
            look(path, line, text);
        }
    }
    for change in new {
        let file = file_in(root, &change.path).filter(|file| file.is_file());
        // What cannot be read git will tell of; what is not text has no lines.
        let text = file
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|bytes| text_of(&change.path, bytes).ok());
        for (at, line) in text.as_deref().unwrap_or_default().lines().enumerate() {
            look(&change.path, at + 1, line);
        }
    }
    let files = changes
        .iter()
        .filter(|change| !change.in_head() && secret_file(&change.path));
    found.extend(files.map(|change| Found {
        path: change.path.clone(),
        line: None,
        kind: "file",
    }));
    found.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    found.truncate(MAX_FOUND);
    Ok(found)
}

/// What `message` is not as the rules want, as messages of the plugin with their values.
pub fn message_problems(rules: &Rules, message: &str) -> Result<Vec<Value>> {
    let subject = message.trim().lines().next().unwrap_or_default();
    // Written by git itself.
    if subject.starts_with("Merge ") || subject.starts_with("Revert \"") {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if rules.conventional && !CONVENTIONAL.is_match(subject) {
        out.push(json!({ "key": "review.message.conventional", "params": {} }));
    }
    if let Some(source) = &rules.pattern {
        let pattern = Regex::new(source).map_err(|_| {
            Error::new("git.message-pattern-invalid").with("pattern", source.clone())
        })?;
        if !pattern.is_match(message.trim()) {
            out.push(json!({ "key": "review.message.pattern", "params": { "pattern": source } }));
        }
    }
    let length = subject.chars().count();
    if rules.subject > 0 && length > rules.subject {
        let params = json!({ "length": length, "limit": rules.subject });
        out.push(json!({ "key": "review.message.long", "params": params }));
    }
    Ok(out)
}

/// What to show the user before the commit is made: `{message: [{key, params}], secrets:
/// [{path, line, kind}]}`.
pub fn review(git: &Git, root: &Path, args: &CommitArgs, rules: &Rules) -> Result<Value> {
    let found = if rules.secrets {
        let status = status(git, root)?;
        secrets(git, root, &chosen(&status, &args.paths)?)?
    } else {
        Vec::new()
    };
    Ok(json!({ "message": message_problems(rules, &args.message)?, "secrets": found }))
}

/// The text new messages begin with: the file git's `commit.template` names, without its
/// comments; empty when there is none.
pub fn template(git: &Git, root: &Path) -> String {
    let named = git.text(
        root,
        &["config", "--type=path", "--get", "commit.template"],
        None,
    );
    let Ok(named) = named else {
        return String::new();
    };
    let text = std::fs::read_to_string(root.join(named.trim())).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
    lines.join("\n").trim_end().to_string()
}

#[cfg(test)]
#[path = "review_test.rs"]
mod tests;
