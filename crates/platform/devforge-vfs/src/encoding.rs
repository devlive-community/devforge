//! Text decoding and encoding for documents.
//!
//! Inside the IDE every document is UTF-8 with `\n` line endings. [`decode_text`] detects how a
//! file is stored (BOM, encoding, dominant line separator) and [`encode_text`] restores that
//! format on save, so opening and saving a file never changes its bytes unexpectedly. Files with
//! mixed line endings are saved with their dominant separator.

use encoding_rs::{Encoding, GBK, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use serde::{Deserialize, Serialize};

use devforge_base::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineSeparator {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineSeparator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

/// How a file is stored on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFormat {
    /// WHATWG encoding name, e.g. `UTF-8`, `GBK`, `windows-1252`.
    pub encoding: String,
    pub bom: bool,
    pub line_separator: LineSeparator,
}

impl Default for TextFormat {
    fn default() -> Self {
        Self {
            encoding: UTF_8.name().to_string(),
            bom: false,
            line_separator: LineSeparator::Lf,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    /// UTF-8 text with `\n` line endings.
    pub text: String,
    pub format: TextFormat,
    /// Some bytes could not be decoded and were replaced with U+FFFD.
    pub lossy: bool,
}

/// The fallback encoding that has [`decode_text`] tell from the bytes: GBK for Chinese text,
/// else windows-1252.
pub const GUESS: &str = "guess";

/// The encoding of `bytes`, which are not UTF-8: GBK when nearly all that is not ASCII are
/// pairs of common Chinese characters and punctuation, else windows-1252, which takes any bytes.
fn guess(bytes: &[u8]) -> &'static Encoding {
    let (mut common, mut other) = (0_usize, 0_usize);
    let mut rest = bytes;
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        if first < 0x80 {
            continue;
        }
        match after.first() {
            Some(&second) if second >= 0xA1 && matches!(first, 0xA1..=0xA3 | 0xB0..=0xF7) => {
                common += 1;
                rest = &after[1..];
            }
            // The other characters of GBK, and accented letters before plain ones.
            Some(&second) if second >= 0x40 => {
                other += 1;
                rest = &after[1..];
            }
            _ => other += 1,
        }
    }
    if common > 0 && common >= other * 9 && GBK.decode_without_bom_handling(bytes).1.eq(&false) {
        GBK
    } else {
        WINDOWS_1252
    }
}

/// Decodes file bytes. Without a BOM, valid UTF-8 wins; otherwise `fallback_encoding` (a WHATWG
/// label such as `gbk`, or [`GUESS`]) is used, defaulting to UTF-8 when the label is unknown.
pub fn decode_text(bytes: &[u8], fallback_encoding: &str) -> DecodedText {
    let (encoding, bom, body) = match Encoding::for_bom(bytes) {
        Some((encoding, bom_len)) => (encoding, true, &bytes[bom_len..]),
        None if std::str::from_utf8(bytes).is_ok() => (UTF_8, false, bytes),
        None if fallback_encoding == GUESS => (guess(bytes), false, bytes),
        None => (
            Encoding::for_label(fallback_encoding.as_bytes()).unwrap_or(UTF_8),
            false,
            bytes,
        ),
    };
    decoded(encoding, bom, body)
}

/// Whether [`decode_text`] finds text stored as `format` to be that by itself: UTF-8, or what
/// begins with a byte order mark.
pub fn told_by_bytes(format: &TextFormat) -> bool {
    format.bom || Encoding::for_label(format.encoding.as_bytes()) == Some(UTF_8)
}

/// Decodes file bytes as `encoding` (a WHATWG label) whatever they look like; a BOM of that
/// encoding is left out. `vfs.encoding.unknown` when there is no such encoding.
pub fn decode_text_as(bytes: &[u8], encoding: &str) -> Result<DecodedText> {
    let known = Encoding::for_label(encoding.as_bytes())
        .ok_or_else(|| Error::new("vfs.encoding.unknown").with("encoding", encoding))?;
    let bom = Encoding::for_bom(bytes).filter(|(found, _)| *found == known);
    Ok(decoded(
        known,
        bom.is_some(),
        &bytes[bom.map_or(0, |(_, length)| length)..],
    ))
}

fn decoded(encoding: &'static Encoding, bom: bool, body: &[u8]) -> DecodedText {
    let (decoded, lossy) = encoding.decode_without_bom_handling(body);
    let line_separator = dominant_separator(&decoded);
    DecodedText {
        text: normalize_newlines(&decoded),
        format: TextFormat {
            encoding: encoding.name().to_string(),
            bom,
            line_separator,
        },
        lossy,
    }
}

/// Encodes normalized text back into `format`.
///
/// Fails with `vfs.encoding.unmappable` when the text contains characters the target encoding
/// cannot represent, so nothing is silently lost on save.
pub fn encode_text(text: &str, format: &TextFormat) -> Result<Vec<u8>> {
    let encoding = Encoding::for_label(format.encoding.as_bytes())
        .ok_or_else(|| Error::new("vfs.encoding.unknown").with("encoding", &*format.encoding))?;
    let with_separators = match format.line_separator {
        LineSeparator::Lf => text.to_string(),
        other => text.replace('\n', other.as_str()),
    };
    let mut out = Vec::with_capacity(with_separators.len() + 3);
    if encoding == UTF_16LE || encoding == UTF_16BE {
        // encoding_rs only decodes UTF-16; encode it directly.
        if format.bom {
            out.extend_from_slice(if encoding == UTF_16LE {
                &[0xFF, 0xFE]
            } else {
                &[0xFE, 0xFF]
            });
        }
        for unit in with_separators.encode_utf16() {
            let bytes = if encoding == UTF_16LE {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            };
            out.extend_from_slice(&bytes);
        }
        return Ok(out);
    }
    if format.bom && encoding == UTF_8 {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    let (encoded, used, unmappable) = encoding.encode(&with_separators);
    if unmappable || used != encoding {
        return Err(Error::new("vfs.encoding.unmappable").with("encoding", &*format.encoding));
    }
    out.extend_from_slice(&encoded);
    Ok(out)
}

fn dominant_separator(text: &str) -> LineSeparator {
    let bytes = text.as_bytes();
    let (mut lf, mut crlf, mut cr) = (0_usize, 0_usize, 0_usize);
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                crlf += 1;
                index += 1;
            }
            b'\r' => cr += 1,
            b'\n' => lf += 1,
            _ => {}
        }
        index += 1;
    }
    if crlf > lf && crlf >= cr {
        LineSeparator::CrLf
    } else if cr > lf && cr > crlf {
        LineSeparator::Cr
    } else {
        LineSeparator::Lf
    }
}

fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
#[path = "encoding_test.rs"]
mod tests;
