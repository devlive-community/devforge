//! The modified UTF-8 of class file strings: zero as two bytes, and characters beyond the
//! basic plane as two three-byte surrogates.

use devforge_base::Result;

use crate::reader::malformed;

/// The text of `bytes`; an unpaired surrogate becomes U+FFFD.
pub fn decode(bytes: &[u8]) -> Result<String> {
    if bytes.iter().all(|b| *b != 0 && *b < 0x80) {
        // Plain ASCII, the common case.
        return Ok(bytes.iter().map(|b| char::from(*b)).collect());
    }
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let b = bytes[at];
        let continuation = |n: usize| -> Result<u16> {
            match bytes.get(at + n) {
                Some(c) if c & 0xc0 == 0x80 => Ok(u16::from(c & 0x3f)),
                _ => Err(malformed("utf8")),
            }
        };
        if b == 0 {
            return Err(malformed("utf8"));
        } else if b < 0x80 {
            units.push(u16::from(b));
            at += 1;
        } else if b & 0xe0 == 0xc0 {
            units.push((u16::from(b & 0x1f) << 6) | continuation(1)?);
            at += 2;
        } else if b & 0xf0 == 0xe0 {
            units.push((u16::from(b & 0x0f) << 12) | (continuation(1)? << 6) | continuation(2)?);
            at += 3;
        } else {
            return Err(malformed("utf8"));
        }
    }
    Ok(char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect())
}
