//! Secrets taken out of what is sent: keys of the big clouds and code hosts, private key blocks,
//! JSON web tokens, passwords in connection strings and in `password = …` lines. Each is
//! replaced by `[REDACTED:<kind>]`, and the kinds found are reported so the UI can say so.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::model::{Block, FimRequest, Request};

/// What was taken out of a text: how many of each kind.
pub type Redactions = BTreeMap<&'static str, usize>;

struct Pattern {
    kind: &'static str,
    regex: Regex,
    /// The group holding the secret; 0 for the whole match.
    group: usize,
}

fn patterns() -> &'static [Pattern] {
    static PATTERNS: OnceLock<Vec<Pattern>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let pattern = |kind, source: &str, group| Pattern {
            kind,
            regex: Regex::new(source).expect("a valid pattern"),
            group,
        };
        vec![
            pattern(
                "private-key",
                r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
                0,
            ),
            pattern("aws-access-key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", 0),
            pattern("aliyun-access-key", r"\bLTAI[0-9A-Za-z]{12,24}\b", 0),
            pattern("tencent-secret-id", r"\bAKID[0-9A-Za-z]{32}\b", 0),
            pattern("google-api-key", r"\bAIza[0-9A-Za-z_\-]{35}\b", 0),
            pattern("github-token", r"\b(?:gh[pousr]_[0-9A-Za-z]{36,}|github_pat_[0-9A-Za-z_]{40,})\b", 0),
            pattern("gitlab-token", r"\bglpat-[0-9A-Za-z_\-]{20,}\b", 0),
            pattern("slack-token", r"\bxox[abposr]-[0-9A-Za-z\-]{10,}\b", 0),
            pattern("api-key", r"\bsk-(?:ant-|proj-)?[0-9A-Za-z_\-]{20,}\b", 0),
            pattern(
                "jwt",
                r"\beyJ[0-9A-Za-z_\-]{8,}\.eyJ[0-9A-Za-z_\-]{8,}\.[0-9A-Za-z_\-]{8,}\b",
                0,
            ),
            pattern("connection-password", r"\b[a-z][a-z0-9+.\-]*://[^\s:/@]+:([^\s@/]+)@", 1),
            // Quoted, anywhere: a literal in code or a value in JSON.
            pattern(
                "password",
                r#"(?i)(?:password|passwd|pwd|secret|api[_\-]?key|access[_\-]?token)["']?\s*[:=]\s*["']([^"'\s]{6,})["']"#,
                1,
            ),
            // Bare, only on a line of its own as configuration files and environments write it.
            pattern(
                "password",
                r#"(?im)^\s*(?:export\s+)?[A-Za-z0-9_.\-]*(?:password|passwd|pwd|secret|api[_\-]?key|access[_\-]?token)\s*[:=]\s*([^\s"',;]{6,})\s*$"#,
                1,
            ),
        ]
    })
}

/// `text` with its secrets replaced, and what was replaced.
pub fn redact(text: &str) -> (String, Redactions) {
    let mut found = Redactions::new();
    let mut text = text.to_string();
    for pattern in patterns() {
        if !pattern.regex.is_match(&text) {
            continue;
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for captures in pattern.regex.captures_iter(&text) {
            let Some(secret) = captures.get(pattern.group) else {
                continue;
            };
            if secret.as_str().starts_with("[REDACTED:") {
                continue;
            }
            out.push_str(&text[last..secret.start()]);
            out.push_str("[REDACTED:");
            out.push_str(pattern.kind);
            out.push(']');
            last = secret.end();
            *found.entry(pattern.kind).or_default() += 1;
        }
        out.push_str(&text[last..]);
        text = out;
    }
    (text, found)
}

fn merge(into: &mut Redactions, found: Redactions) {
    for (kind, count) in found {
        *into.entry(kind).or_default() += count;
    }
}

fn clean(text: &mut String, found: &mut Redactions) {
    let (redacted, kinds) = redact(text);
    if !kinds.is_empty() {
        *text = redacted;
        merge(found, kinds);
    }
}

/// Takes the secrets out of every text a request sends: the system prompt, text blocks and tool
/// results (what the model already said, thinking and tool inputs are left as they were, since
/// changing them would break what the provider checks).
pub fn redact_request(request: &mut Request) -> Redactions {
    let mut found = Redactions::new();
    for part in &mut request.system {
        clean(&mut part.text, &mut found);
    }
    for message in &mut request.messages {
        if message.role != crate::model::Role::User {
            continue;
        }
        for block in &mut message.content {
            match block {
                Block::Text { text } => clean(text, &mut found),
                Block::ToolResult { content, .. } => clean(content, &mut found),
                _ => {}
            }
        }
    }
    found
}

/// Takes the secrets out of the code around the cursor.
pub fn redact_fim(request: &mut FimRequest) -> Redactions {
    let mut found = Redactions::new();
    clean(&mut request.prefix, &mut found);
    clean(&mut request.suffix, &mut found);
    found
}

/// Takes the secrets out of `texts`.
pub fn redact_texts(texts: &mut [String]) -> Redactions {
    let mut found = Redactions::new();
    for text in texts {
        clean(text, &mut found);
    }
    found
}

#[cfg(test)]
#[path = "redact_test.rs"]
mod tests;
