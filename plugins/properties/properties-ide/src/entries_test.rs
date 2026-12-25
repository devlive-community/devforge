use super::*;

#[test]
fn properties_are_read_with_their_places() {
    let text = "# c\na.b = one\\\n  two\nempty=\nalone\nk\\ x: \\u4f60\n=nokey\n";
    let all = entries(text);
    let told: Vec<(&str, &str)> = all.iter().map(|e| (&*e.key, &*e.value)).collect();
    assert_eq!(
        told,
        [
            ("a.b", "onetwo"),
            ("empty", ""),
            ("alone", ""),
            ("k x", "你")
        ]
    );
    assert_eq!(&text[all[0].key_range.clone()], "a.b");
    assert_eq!(&text[all[0].value_range.clone()], "one\\\n  two");
    assert!(text[all[1].value_range.start..].starts_with("\nalone"));
    assert!(all[1].separated && !all[2].separated);
}

#[test]
fn what_is_written_reads_the_same() {
    for value in [" two  words ", "a\\b\n\tc", "你好 😀", "#x = !y:"] {
        for ascii in [true, false] {
            let text = format!(
                "{}={}\n",
                escape_key(value, ascii),
                escape_value(value, ascii)
            );
            assert!(!ascii || text.is_ascii());
            let all = entries(&text);
            assert_eq!((&*all[0].key, &*all[0].value), (value, value), "{text}");
        }
    }
}
