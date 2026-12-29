//! Just enough XML, and Base64, for what Xdebug says.

use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// Without its prefix: `message` of `xdebug:message`.
    pub name: String,
    pub values: HashMap<String, String>,
    pub children: Vec<Self>,
    pub text: String,
}

impl Element {
    /// The attribute `key`, empty without one.
    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    pub fn number(&self, key: &str) -> Option<usize> {
        self.value(key).parse().ok()
    }

    pub fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    /// Its text, decoded where it says it is encoded.
    pub fn content(&self) -> String {
        if self.value("encoding") == "base64" {
            return String::from_utf8_lossy(&decoded(&self.text)).into_owned();
        }
        self.text.clone()
    }
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';') else {
            break;
        };
        let number = |digits: &str, radix| u32::from_str_radix(digits, radix).ok();
        let known = match &rest[1..end] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            name => match name.strip_prefix("#x") {
                Some(digits) => number(digits, 16).and_then(char::from_u32),
                None => name
                    .strip_prefix('#')
                    .and_then(|digits| number(digits, 10))
                    .and_then(char::from_u32),
            },
        };
        match known {
            Some(known) => out.push(known),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

/// Where a tag ends: a `>` in a value does not end it.
fn end_of_tag(text: &str) -> Option<usize> {
    let mut quote = None;
    text.find(|c| {
        match quote {
            Some(q) if c == q => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => return true,
            _ => {}
        }
        false
    })
}

fn opened(tag: &str) -> Element {
    let (name, mut rest) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
    let mut element = Element {
        name: name.rsplit(':').next().unwrap_or(name).to_string(),
        ..Element::default()
    };
    while let Some((key, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            break;
        };
        let Some((value, next)) = after[1..].split_once(quote) else {
            break;
        };
        element
            .values
            .insert(key.trim().to_string(), unescaped(value));
        rest = next;
    }
    element
}

/// The outermost element of `text`.
pub fn read(text: &str) -> Option<Element> {
    let mut open: Vec<Element> = Vec::new();
    let mut rest = text;
    loop {
        let start = rest.find('<')?;
        if let Some(inner) = open.last_mut() {
            inner.text.push_str(&unescaped(&rest[..start]));
        }
        rest = &rest[start..];
        if let Some(inner) = rest.strip_prefix("<![CDATA[") {
            let end = inner.find("]]>")?;
            open.last_mut()?.text.push_str(&inner[..end]);
            rest = &inner[end + 3..];
            continue;
        }
        let end = end_of_tag(rest)?;
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['?', '!']) {
            continue;
        }
        let done = if tag.starts_with('/') {
            open.pop()?
        } else if let Some(tag) = tag.strip_suffix('/') {
            opened(tag)
        } else {
            open.push(opened(tag));
            continue;
        };
        match open.last_mut() {
            Some(parent) => parent.children.push(done),
            None => return Some(done),
        }
    }
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encoded(text: &str) -> String {
    let mut out = String::new();
    for three in text.as_bytes().chunks(3) {
        let at = |index: usize| u32::from(three.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for index in 0..4 {
            if index > three.len() {
                out.push('=');
            } else {
                let letter = (bits >> (18 - 6 * index)) & 63;
                out.push(char::from(LETTERS[letter as usize]));
            }
        }
    }
    out
}

fn decoded(text: &str) -> Vec<u8> {
    let letters = text.bytes().filter_map(|byte| {
        let place = LETTERS.iter().position(|letter| *letter == byte)?;
        u32::try_from(place).ok()
    });
    let (mut out, mut bits, mut count) = (Vec::new(), 0_u32, 0);
    for letter in letters {
        bits = (bits << 6 | letter) & 0xFF_FFFF;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push(((bits >> count) & 0xFF) as u8);
        }
    }
    out
}

#[cfg(test)]
#[path = "xml_test.rs"]
mod tests;
