use super::Cursor;

/// The characters of `text` as Java reads them, with their raw lengths.
fn read(text: &str) -> Vec<(char, usize, bool)> {
    let mut out = Vec::new();
    let mut cursor = Cursor::start();
    while let Some((read, next)) = cursor.read(text) {
        out.push((read.c, read.len, read.bad_escape));
        cursor = next;
    }
    out
}

#[test]
fn decodes_unicode_escapes() {
    assert_eq!(read(r"a\u0062"), [('a', 1, false), ('b', 6, false)]);
    assert_eq!(read(r"\uuu0041"), [('A', 8, false)]);
    // An escaped backslash does not start an escape; the third one does.
    assert_eq!(
        read(r"\\u0041"),
        [
            ('\\', 1, false),
            ('\\', 1, false),
            ('u', 1, false),
            ('0', 1, false),
            ('0', 1, false),
            ('4', 1, false),
            ('1', 1, false)
        ]
    );
    assert_eq!(read(r"\\\u0041")[2], ('A', 6, false));
    // A backslash made by an escape counts as a character, not as a raw backslash.
    assert_eq!(read(r"\u005c\u0041")[1], ('A', 6, false));
}

#[test]
fn pairs_surrogates_and_flags_broken_escapes() {
    assert_eq!(read(r"\uD83D\uDE00"), [('😀', 12, false)]);
    assert_eq!(read(r"\uD83Dx")[0], (char::REPLACEMENT_CHARACTER, 6, false));
    assert_eq!(read(r"\u12g")[0], ('\\', 1, true));
    assert_eq!(read(r"\n")[0], ('\\', 1, false));
}
