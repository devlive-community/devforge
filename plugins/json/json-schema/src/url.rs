//! Just enough of URLs for schema references: resolving one against a base, and splitting
//! off the fragment.

/// The URL `reference` names, read from the document at `base`.
pub fn resolve(base: &str, reference: &str) -> String {
    if has_scheme(reference) {
        return normalize(reference);
    }
    let (base, _) = split_fragment(base);
    if reference.is_empty() {
        return base.to_string();
    }
    if reference.starts_with('#') {
        return format!("{base}{reference}");
    }
    let (scheme, rest) = match base.find(':') {
        Some(at) if has_scheme(base) => (&base[..=at], &base[at + 1..]),
        _ => ("", base),
    };
    if let Some(network) = reference.strip_prefix("//") {
        return normalize(&format!("{scheme}//{network}"));
    }
    // The authority, when there is one: `//host`.
    let (authority, path) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find('/').unwrap_or(after.len());
            (&rest[..2 + end], &after[end..])
        }
        None => ("", rest),
    };
    let path = path.split(['?']).next().unwrap_or(path);
    let joined = if reference.starts_with('/') {
        reference.to_string()
    } else {
        let dir = path.rfind('/').map_or("", |at| &path[..=at]);
        format!("{dir}{reference}")
    };
    normalize(&format!("{scheme}{authority}{joined}"))
}

/// The URL without its fragment, and the fragment (without `#`), percent-decoded.
pub fn split_fragment(url: &str) -> (&str, String) {
    match url.find('#') {
        Some(at) => (&url[..at], percent_decode(&url[at + 1..])),
        None => (url, String::new()),
    }
}

fn has_scheme(text: &str) -> bool {
    let Some(colon) = text.find(':') else {
        return false;
    };
    let scheme = &text[..colon];
    // One letter is a Windows drive, not a scheme.
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `a/./b/../c` to `a/c` in the path of `url`.
fn normalize(url: &str) -> String {
    let (url, fragment) = match url.find('#') {
        Some(at) => (&url[..at], &url[at..]),
        None => (url, ""),
    };
    let path_start = match url.find("://") {
        Some(at) => url[at + 3..].find('/').map_or(url.len(), |p| at + 3 + p),
        None => url
            .find(':')
            .filter(|_| has_scheme(url))
            .map_or(0, |at| at + 1),
    };
    let (head, path) = url.split_at(path_start);
    let mut parts: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            "." => {
                if i == segments.len() - 1 {
                    parts.push("");
                }
            }
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
                if i == segments.len() - 1 {
                    parts.push("");
                }
            }
            other => parts.push(other),
        }
    }
    format!("{head}{}{fragment}", parts.join("/"))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

#[cfg(test)]
#[path = "url_test.rs"]
mod tests;
