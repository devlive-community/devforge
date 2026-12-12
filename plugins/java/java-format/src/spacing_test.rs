use crate::{JavaStyle, format};

fn one_line(source: &str) -> String {
    let wrapped = format!("class A {{\n    void f() {{\n        {source}\n    }}\n}}\n");
    let formatted = format(&wrapped, &JavaStyle::default()).expect("formats");
    let line = formatted.lines().nth(2).expect("the statement");
    line.trim().to_string()
}

#[test]
fn operators_are_spaced_and_prefixes_kept_close() {
    for (source, expected) in [
        ("x=a+b*-c;", "x = a + b * -c;"),
        ("i ++ ;", "i++;"),
        ("x=!done&&i<n;", "x = !done && i < n;"),
        ("y=c?a:b;", "y = c ? a : b;"),
        ("z=a>>b>>>c;", "z = a >> b >>> c;"),
        ("z>>=2;", "z >>= 2;"),
        ("x = a - -b;", "x = a - -b;"),
        ("return -1;", "return -1;"),
        ("o=(String)x;", "o = (String) x;"),
        (
            "ok=o instanceof String s&&s.isEmpty();",
            "ok = o instanceof String s && s.isEmpty();",
        ),
    ] {
        assert_eq!(one_line(source), expected, "{source}");
    }
}

#[test]
fn brackets_generics_and_calls_hold_together() {
    for (source, expected) in [
        (
            "List < Map < K , V >> m = new ArrayList < > ( ) ;",
            "List<Map<K, V>> m = new ArrayList<>();",
        ),
        ("int [ ] a = new int [ 3 ] ;", "int[] a = new int[3];"),
        ("a . b ( c , d ) . e [ 0 ] ;", "a.b(c, d).e[0];"),
        (
            "f(String :: valueOf, this :: g);",
            "f(String::valueOf, this::g);",
        ),
        (
            "Collections.<String>emptyList();",
            "Collections.<String>emptyList();",
        ),
        ("r.run(( ) -> x, y->y);", "r.run(() -> x, y -> y);"),
        ("Class<?extends T> c=null;", "Class<? extends T> c = null;"),
    ] {
        assert_eq!(one_line(source), expected, "{source}");
    }
}
