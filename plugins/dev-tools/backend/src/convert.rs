//! Conversions of a text: encodings, JSON laid out, times, hashes, names and numbers.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use devforge_base::{Error, Result};
use jiff::tz::TimeZone;
use jiff::{Timestamp, civil};
use serde_json::{Value, json};
use sha2::Digest;

use crate::json::laid_out;
use crate::words;

fn text(text: String) -> Value {
    json!({ "text": text })
}

/// Results that have a name each, which the window words.
fn rows(rows: &[(&str, String)]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(id, value)| json!({ "id": id, "value": value }))
        .collect();
    json!({ "rows": rows })
}

fn readable(bytes: Vec<u8>) -> Result<Value> {
    String::from_utf8(bytes)
        .map(text)
        .map_err(|_| Error::new("tools.not-text"))
}

/// Converts `given` as `how` says: `{text}`, or `{rows: [{id, value}]}`. Times are told in
/// `zone` too.
pub fn convert(how: &str, given: &str, zone: &TimeZone) -> Result<Value> {
    match how {
        "base64-encode" => Ok(text(STANDARD.encode(given))),
        "base64-decode" => {
            let bare: String = given.split_whitespace().collect();
            let bare = bare.trim_end_matches('=');
            let bytes = STANDARD_NO_PAD
                .decode(bare)
                .or_else(|_| URL_SAFE_NO_PAD.decode(bare))
                .map_err(|_| Error::new("tools.base64-invalid"))?;
            readable(bytes)
        }
        "url-encode" => Ok(text(url_encoded(given))),
        "url-decode" => url_decoded(given),
        "json-format" => laid_out(given, false).map(text),
        "json-minify" => laid_out(given, true).map(text),
        "java-escape" => Ok(text(escaped(given))),
        "java-unescape" => unescaped(given).map(text),
        "time" => time(given.trim(), zone),
        "hash" => Ok(rows(&[
            ("md5", hex(&md5::Md5::digest(given))),
            ("sha1", hex(&sha1::Sha1::digest(given))),
            ("sha256", hex(&sha2::Sha256::digest(given))),
        ])),
        "case" => Ok(rows(&[
            ("camel", words::camel(given)),
            ("pascal", words::pascal(given)),
            ("snake", words::joined(given, "_")),
            ("constant", words::joined(given, "_").to_uppercase()),
            ("kebab", words::joined(given, "-")),
        ])),
        "number" => number(given.trim()),
        _ => Err(Error::new("tools.conversion-unknown").with("how", how)),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn url_encoded(given: &str) -> String {
    let mut out = String::new();
    for byte in given.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn url_decoded(given: &str) -> Result<Value> {
    let given = given.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < given.len() {
        let digits = given.get(at + 1..at + 3);
        match given[at] {
            b'%' => {
                let byte = digits
                    .filter(|d| d.iter().all(u8::is_ascii_hexdigit))
                    .and_then(|d| std::str::from_utf8(d).ok())
                    .and_then(|d| u8::from_str_radix(d, 16).ok())
                    .ok_or_else(|| Error::new("tools.url-invalid"))?;
                out.push(byte);
                at += 2;
            }
            b'+' => out.push(b' '),
            byte => out.push(byte),
        }
        at += 1;
    }
    readable(out)
}

/// `given` as it is written between the quotes of a Java string.
pub fn escaped(given: &str) -> String {
    let mut out = String::new();
    for c in given.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' | '\\' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            c => {
                let mut units = [0; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out
}

fn unescaped(given: &str) -> Result<String> {
    let wrong = || Error::new("tools.escape-invalid");
    let mut units: Vec<u16> = Vec::new();
    let mut chars = given.chars().peekable();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next().ok_or_else(wrong)? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                '0' => '\0',
                'u' => {
                    while chars.next_if_eq(&'u').is_some() {}
                    let mut unit = 0;
                    for _ in 0..4 {
                        let digit = chars.next().and_then(|c| c.to_digit(16));
                        unit = unit * 16 + digit.ok_or_else(wrong)?;
                    }
                    units.push(u16::try_from(unit).map_err(|_| wrong())?);
                    continue;
                }
                c @ ('"' | '\'' | '\\') => c,
                _ => return Err(wrong()),
            },
            c => c,
        };
        units.extend(c.encode_utf16(&mut [0; 2]).iter());
    }
    String::from_utf16(&units).map_err(|_| wrong())
}

/// The moment `given` names: seconds or milliseconds since 1970, or a date, in `zone` unless
/// it says otherwise.
fn moment(given: &str, zone: &TimeZone) -> Option<Timestamp> {
    if let Ok(number) = given.parse::<i64>() {
        // Seconds reach the year 5138 with eleven digits.
        return if number.unsigned_abs() < 100_000_000_000 {
            Timestamp::from_second(number).ok()
        } else {
            Timestamp::from_millisecond(number).ok()
        };
    }
    if let Ok(moment) = given.parse::<Timestamp>() {
        return Some(moment);
    }
    let at = given.replace('/', "-");
    let at: civil::DateTime = at.parse().ok()?;
    zone.to_ambiguous_timestamp(at).compatible().ok()
}

fn time(given: &str, zone: &TimeZone) -> Result<Value> {
    let moment = moment(given, zone).ok_or_else(|| Error::new("tools.time-invalid"))?;
    let told = |zone: TimeZone| {
        let at = moment.to_zoned_datetime(zone);
        let part = if at.subsec_nanosecond() == 0 {
            ""
        } else {
            "%.3f"
        };
        at.strftime(&format!("%Y-%m-%d %H:%M:%S{part} %:z"))
            .to_string()
    };
    Ok(rows(&[
        ("local", told(zone.clone())),
        ("utc", told(TimeZone::UTC)),
        ("iso", moment.to_string()),
        ("seconds", moment.as_second().to_string()),
        ("milliseconds", moment.as_millisecond().to_string()),
    ]))
}

fn number(given: &str) -> Result<Value> {
    let bare = given.replace(['_', ' '], "").to_lowercase();
    let (minus, digits) = match bare.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", bare.as_str()),
    };
    let (digits, base) = [("0x", 16), ("0b", 2), ("0o", 8)]
        .iter()
        .find_map(|(mark, base)| Some((digits.strip_prefix(mark)?, *base)))
        .unwrap_or((digits, 10));
    // `from_str_radix` would take another sign.
    let number = Some(digits)
        .filter(|digits| !digits.starts_with(['+', '-']))
        .and_then(|digits| u128::from_str_radix(digits, base).ok())
        .ok_or_else(|| Error::new("tools.number-invalid"))?;
    Ok(rows(&[
        ("decimal", format!("{minus}{number}")),
        ("hexadecimal", format!("{minus}0x{number:X}")),
        ("octal", format!("{minus}0o{number:o}")),
        ("binary", format!("{minus}0b{number:b}")),
    ]))
}

#[cfg(test)]
#[path = "convert_test.rs"]
mod tests;
