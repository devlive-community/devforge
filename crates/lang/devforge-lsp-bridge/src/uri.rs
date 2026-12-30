//! `file:` URIs, as language servers name documents and folders, and the paths in the IDE of
//! what servers name otherwise (`jdt://contents/...` for a library's class).

use std::path::{Path, PathBuf};

/// Bytes a path keeps as they are in a URI; the others are percent-encoded.
fn keeps(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// The `file:` URI of an absolute path: `/a b/c` → `file:///a%20b/c`, `C:\a` → `file:///c%3A/a`
/// as servers on Windows expect (drive letter lowercased, its colon encoded).
pub fn file_uri(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        text = format!("/{}{}", bytes[0].to_ascii_lowercase() as char, &text[1..]);
    }
    let mut uri = String::from("file://");
    for byte in text.bytes() {
        if keeps(byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// The path of a `file:` URI; `None` for other schemes and for URIs that do not decode.
pub fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file://host/path` names another machine: not a path here.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let text = decoded(rest)?;
    let drive = text.as_bytes();
    if drive.len() >= 3 && drive[2] == b':' && drive[1].is_ascii_alphabetic() {
        // `/c:/a` → `C:/a`, on any system: the path came from Windows.
        let letter = drive[1].to_ascii_uppercase() as char;
        return Some(PathBuf::from(format!("{letter}{}", &text[2..])));
    }
    Some(PathBuf::from(text))
}

/// The scheme of the paths of files in archives, as servers name them: the IDE reads `jar:` paths
/// of its own, written otherwise, so theirs are kept apart.
pub const LIBRARY: &str = "library";
/// The scheme of files in archives, both to servers and to the IDE.
const ARCHIVE: &str = "jar";

/// `text` with its percent-encoded bytes decoded; none when they do not decode.
pub fn decoded(text: &str) -> Option<String> {
    let raw = text.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' {
            let high = hex(*raw.get(index + 1)?)?;
            let low = hex(*raw.get(index + 2)?)?;
            bytes.push(high * 16 + low);
            index += 3;
        } else {
            bytes.push(raw[index]);
            index += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

/// Where in the IDE a place a server names is: the local path of a `file:` URI; for another
/// scheme, `<scheme>:///<the URI encoded>/<name>`, the URI kept whole in one segment for the
/// plugin serving the scheme to read it back (see [`opaque_uri`]), and the name the file shows
/// after it (its last segment, `.class` read as `.java`). Files in archives have the scheme
/// [`LIBRARY`]. None for what is not a URI.
pub fn location_path(uri: &str) -> Option<String> {
    if uri.starts_with("file:") {
        return file_path(uri).map(|path| path.display().to_string());
    }
    let (scheme, rest) = uri.split_once("://")?;
    let valid = scheme
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if !valid {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    let last = path
        .rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(scheme);
    let name = match last.strip_suffix(".class") {
        Some(stem) => format!("{stem}.java"),
        None => last.to_string(),
    };
    let mut encoded = String::with_capacity(uri.len() * 2);
    for byte in uri.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    let scheme = scheme.to_ascii_lowercase();
    let scheme = if scheme == ARCHIVE { LIBRARY } else { &scheme };
    Some(format!("{scheme}:///{encoded}/{name}"))
}

/// The URI a path of [`location_path`] keeps: its first segment decoded.
pub fn opaque_uri(path: &str) -> Option<String> {
    let (_, rest) = path.split_once(":///")?;
    decoded(rest.split('/').next()?)
}

#[cfg(test)]
#[path = "uri_test.rs"]
mod tests;
