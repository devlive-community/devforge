//! Removing what could name a user, a project or a file from crash text.

/// The longest message a crash report keeps, in characters.
const MESSAGE_LIMIT: usize = 300;

/// `text` with quoted text (`"…"`, `'…'`, `` `…` ``) emptied and every word holding a path
/// separator replaced by `<path>`, cut to a few hundred characters.
pub fn redact(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut quoted = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // An apostrophe inside a word (don't) opens nothing.
        let opens =
            matches!(c, '"' | '`') || (c == '\'' && (i == 0 || !chars[i - 1].is_alphanumeric()));
        if opens {
            quoted.push(c);
            quoted.push('…');
            match chars[i + 1..].iter().position(|x| *x == c) {
                Some(length) => {
                    quoted.push(c);
                    i += length + 2;
                    continue;
                }
                None => break,
            }
        }
        quoted.push(c);
        i += 1;
    }
    let words: Vec<String> = quoted
        .split(' ')
        .map(|word| {
            if word.contains('/') || word.contains('\\') {
                "<path>".to_string()
            } else {
                word.to_string()
            }
        })
        .collect();
    words.join(" ").chars().take(MESSAGE_LIMIT).collect()
}

/// A source location (`file:line:column`) kept only when it is in this project's sources
/// (relative, under `crates/` or `plugins/`) or a published crate (from the cargo registry,
/// kept from the crate's folder on); anything else is `<path>`.
pub fn redact_location(location: &str) -> String {
    let normalized = location.replace('\\', "/");
    let relative = normalized.trim_start_matches("./");
    if relative.starts_with("crates/") || relative.starts_with("plugins/") {
        return relative.to_string();
    }
    if let Some(at) = normalized.find("/registry/src/") {
        let rest = &normalized[at + "/registry/src/".len()..];
        if let Some((_, from_crate)) = rest.split_once('/') {
            return from_crate.to_string();
        }
    }
    if normalized.starts_with("/rustc/") {
        return normalized.split_once("/library/").map_or_else(
            || "<path>".to_string(),
            |(_, rest)| format!("library/{rest}"),
        );
    }
    "<path>".to_string()
}

/// The frames of a captured backtrace (its `Display` text): function names, with their
/// locations through [`redact_location`].
pub fn redact_frames(backtrace: &str) -> Vec<String> {
    let mut frames: Vec<String> = Vec::new();
    for line in backtrace.lines() {
        let line = line.trim();
        if let Some(location) = line.strip_prefix("at ") {
            if let Some(last) = frames.last_mut() {
                last.push_str(" @ ");
                last.push_str(&redact_location(location));
            }
        } else if let Some((number, name)) = line.split_once(": ")
            && number.chars().all(|c| c.is_ascii_digit())
        {
            frames.push(name.to_string());
        }
    }
    frames
}

#[cfg(test)]
#[path = "redact_test.rs"]
mod tests;
