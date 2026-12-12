//! The text a JSON string stands for.

/// The text of string token `token` (with its quotes, `"` or `'`), escapes read; what is
/// broken is kept as written.
pub fn unescape(token: &str) -> String {
    let quote = token.chars().next().unwrap_or('"');
    let inner = token.strip_prefix(quote).unwrap_or(token);
    let inner = inner.strip_suffix(quote).unwrap_or(inner);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let unit = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let hex: String = chars.by_ref().take(4).collect();
                    u32::from_str_radix(&hex, 16)
                        .ok()
                        .filter(|_| hex.len() == 4)
                };
                match unit(&mut chars) {
                    Some(high @ 0xd800..=0xdbff) => {
                        // A surrogate pair: `😀`.
                        let low = (chars.next_if_eq(&'\\').is_some()
                            && chars.next_if_eq(&'u').is_some())
                        .then(|| unit(&mut chars))
                        .flatten();
                        let code = low
                            .filter(|low| (0xdc00..=0xdfff).contains(low))
                            .map(|low| 0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00));
                        out.push(code.and_then(char::from_u32).unwrap_or('\u{fffd}'));
                    }
                    Some(code) => out.push(char::from_u32(code).unwrap_or('\u{fffd}')),
                    None => out.push('\u{fffd}'),
                }
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}
