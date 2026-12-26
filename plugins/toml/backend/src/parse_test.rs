use super::{Kind, is_date, number, parse};

fn problems(text: &str) -> Vec<String> {
    let one = |p: &super::Problem| format!("{} {}", &p.key[5..], &text[p.span.start..p.span.end]);
    parse(text).problems.iter().map(one).collect()
}

#[test]
fn a_whole_file_is_read() {
    let text = "# top\na = 1\nb.\"c d\".e = 'x\\n'\n\n[t . u]\nlist = [\n  1, # one\n  { k = true, j = 2.5 },\n]\r\n[[arr]]\ns = \"\"\"\n a\\u00e9 \\\n   b\"\"\"\"\nd = 1979-05-27 07:32:00Z\n";
    let document = parse(text);
    assert_eq!(document.problems, []);
    assert_eq!(document.entries.len(), 2);
    assert_eq!(document.comments.len(), 2);
    let b = &document.entries[1];
    let names: Vec<&str> = b.keys.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["b", "c d", "e"]);
    assert_eq!(b.value.kind, Kind::String("x\\n".into()));
    let [t, arr] = &document.tables[..] else {
        panic!("two tables")
    };
    assert!(!t.array && arr.array);
    let Kind::Array(items) = &t.entries[0].value.kind else {
        panic!("an array")
    };
    assert!(matches!(&items[1].kind, Kind::Table(entries) if entries.len() == 2));
    assert_eq!(arr.entries[0].value.kind, Kind::String(" aé b\"".into()));
    assert_eq!(arr.entries[1].value.kind, Kind::Date);
}

#[test]
fn numbers_and_dates() {
    for (word, value) in [
        ("0", 0.0),
        ("-17", -17.0),
        ("1_000", 1000.0),
        ("0xFf", 255.0),
        ("0b11", 3.0),
        ("1e3", 1000.0),
        ("6.5E-1", 0.65),
    ] {
        assert_eq!(number(word), Some(value), "{word}");
    }
    for word in [
        "01", "1_", "_1", "1__0", "1.", ".5", "1.e2", "-0x1", "", "1a", "--1",
    ] {
        assert_eq!(number(word), None, "{word}");
    }
    for word in [
        "1979-05-27",
        "1979-05-27T07:32:00.99-07:00",
        "1979-05-27t07:32Z",
    ] {
        assert!(is_date(word), "{word}");
    }
    for word in [
        "1979-5-27",
        "1979-05-27T",
        "1979-05-27T07:32:00.",
        "1979-05-27ZZ",
        "1979-05-2é",
    ] {
        assert!(!is_date(word), "{word}");
    }
}

#[test]
fn a_mistake_is_told_once_and_the_rest_is_read() {
    assert_eq!(problems("a = \nb = 1\n"), ["value-expected ="]);
    assert_eq!(problems("name\nb = 1\n"), ["equals-expected name"]);
    assert_eq!(
        problems("a = hello big world # x\nb = 1"),
        ["unquoted-string hello big world "]
    );
    assert_eq!(problems("a = \"x\nb = 1"), ["unterminated-string \"x"]);
    assert_eq!(problems("a = \"\\q\""), ["bad-escape \\q"]);
    assert_eq!(problems("a = 1 2"), ["end-expected 2"]);
    assert_eq!(problems("[a\nb = 1"), ["unclosed-header [a"]);
    assert_eq!(problems("a = [1 2]"), ["comma-expected "]);
    assert_eq!(
        problems("a = [1,\nb = 1\n"),
        ["unquoted-string b = 1", "unclosed-array ["]
    );
    assert_eq!(problems("a = [1\nb = 1\n"), ["unclosed-array ["]);
    assert_eq!(problems("a = { x = 1\nb = 1\n"), ["unclosed-table {"]);
    assert_eq!(problems("a = 05"), ["unknown-value 05"]);
    assert_eq!(problems("= 1"), ["key-expected "]);
}

/// Whatever is typed, reading it ends and stays within the text.
#[test]
fn any_beginning_of_a_file_can_be_read() {
    let text = "[a.\"b\"]\nx = [1, { y = '''z''', w = 2020-01-01 }, \"\\u12\"]\n[[é]]\n= ] } , { [\n\"\"\"\n";
    for (at, _) in text.char_indices() {
        for part in [&text[..at], &text[at..]] {
            for problem in parse(part).problems {
                assert!(
                    part.get(problem.span.start..problem.span.end).is_some(),
                    "{part:?} {problem:?}"
                );
            }
        }
    }
    let deep = format!("a = {}", "[".repeat(10_000));
    assert!(
        parse(&deep)
            .problems
            .iter()
            .any(|p| p.key == "toml.too-deep")
    );
}
