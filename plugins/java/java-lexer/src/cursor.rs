//! Reading Java source as the language sees it: Unicode escapes (`\u0041`) are characters,
//! decoded before anything else, while every position stays a byte offset in the raw text.

/// A character as read, and how many raw bytes it took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Read {
    pub c: char,
    pub len: usize,
    /// It was written as an escape that is not a valid one (`\u12`); it reads as `\`.
    pub bad_escape: bool,
}

/// A position in the raw text and what decoding needs to know there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub at: usize,
    /// True after an odd number of raw backslashes in a row: the next `\u` is not an escape.
    odd_backslashes: bool,
}

impl Cursor {
    pub fn start() -> Self {
        Self {
            at: 0,
            odd_backslashes: false,
        }
    }

    /// The character at the cursor, and the cursor after it.
    pub fn read(self, text: &str) -> Option<(Read, Self)> {
        let raw = text[self.at..].chars().next()?;
        if raw == '\\' && !self.odd_backslashes {
            if let Some((c, len)) = escape(text, self.at) {
                return Some((
                    Read {
                        c,
                        len,
                        bad_escape: false,
                    },
                    Self {
                        at: self.at + len,
                        odd_backslashes: false,
                    },
                ));
            }
            let bad_escape = text[self.at + 1..].starts_with('u');
            return Some((
                Read {
                    c: '\\',
                    len: 1,
                    bad_escape,
                },
                Self {
                    at: self.at + 1,
                    odd_backslashes: true,
                },
            ));
        }
        Some((
            Read {
                c: raw,
                len: raw.len_utf8(),
                bad_escape: false,
            },
            Self {
                at: self.at + raw.len_utf8(),
                odd_backslashes: raw == '\\' && !self.odd_backslashes,
            },
        ))
    }
}

/// The unit of a `\uXXXX` escape (any number of `u`s) at `at`, and its raw length.
fn unit(text: &str, at: usize) -> Option<(u16, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b'\\') || bytes.get(at + 1) != Some(&b'u') {
        return None;
    }
    let mut digits = at + 1;
    while bytes.get(digits) == Some(&b'u') {
        digits += 1;
    }
    let hex = text.get(digits..digits + 4)?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let unit = u16::from_str_radix(hex, 16).ok()?;
    Some((unit, digits + 4 - at))
}

/// The character an escape at `at` stands for, and its raw length. Two escapes making a
/// surrogate pair are one character; a lone surrogate reads as U+FFFD.
fn escape(text: &str, at: usize) -> Option<(char, usize)> {
    let (first, len) = unit(text, at)?;
    if let Some(c) = char::from_u32(u32::from(first)) {
        return Some((c, len));
    }
    if (0xD800..0xDC00).contains(&first)
        && let Some((second, more)) = unit(text, at + len)
        && (0xDC00..0xE000).contains(&second)
    {
        let c = 0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00);
        return Some((
            char::from_u32(c).unwrap_or(char::REPLACEMENT_CHARACTER),
            len + more,
        ));
    }
    Some((char::REPLACEMENT_CHARACTER, len))
}

#[cfg(test)]
#[path = "cursor_test.rs"]
mod tests;
