//! The file patterns that tie files to schemas (`fileMatch`): `*` within a name, `**` across
//! folders, `?` one character, and `!` in front to leave files out. A pattern without `/`
//! looks at the file name; one with `/` at the end of the path.

/// Whether the file at `path` matches `patterns`: one pattern that is not a `!` one matches
/// it, and no `!` one does.
pub fn matches_any(patterns: &[String], path: &str) -> bool {
    let path = path.replace('\\', "/");
    let mut matched = false;
    for pattern in patterns {
        if let Some(excluded) = pattern.strip_prefix('!') {
            if matches(excluded, &path) {
                return false;
            }
        } else if !matched && matches(pattern, &path) {
            matched = true;
        }
    }
    matched
}

/// Whether one pattern matches the file at `path` (with `/` separators).
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim_start_matches("./");
    if !pattern.contains('/') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return glob(pattern.as_bytes(), name.as_bytes());
    }
    let anchored = if pattern.starts_with("**/") || pattern.starts_with('/') {
        pattern.to_string()
    } else {
        format!("**/{pattern}")
    };
    glob(
        anchored.trim_start_matches('/').as_bytes(),
        path.trim_start_matches('/').as_bytes(),
    )
}

/// Glob matching with backtracking over the last `*` and the last `**`.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // Where to go back to: after a `*` (within a name) or a `**` (across folders).
    let mut star: Option<(usize, usize)> = None;
    let mut globstar: Option<(usize, usize)> = None;
    while t < text.len() {
        if pattern[p..].starts_with(b"**/") {
            globstar = Some((p + 3, t));
            star = None;
            p += 3;
        } else if pattern[p..].starts_with(b"**") {
            // `**` at the end takes the rest.
            return true;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p + 1, t));
            p += 1;
        } else if p < pattern.len()
            && (pattern[p] == text[t] || (pattern[p] == b'?' && text[t] != b'/'))
        {
            p += 1;
            t += 1;
        } else if let Some((sp, st)) = star.filter(|&(_, st)| text[st] != b'/') {
            star = Some((sp, st + 1));
            p = sp;
            t = st + 1;
        } else if let Some((gp, gt)) = globstar {
            // `**/` takes one more folder.
            let Some(slash) = text[gt..].iter().position(|&c| c == b'/') else {
                return false;
            };
            globstar = Some((gp, gt + slash + 1));
            star = None;
            p = gp;
            t = gt + slash + 1;
        } else {
            return false;
        }
    }
    while pattern[p..].starts_with(b"*") {
        p += 1;
    }
    p == pattern.len()
}

#[cfg(test)]
#[path = "glob_test.rs"]
mod tests;
