use devforge_java_resolve::ClassSet;

use super::{Source, native_facts};
use crate::fact::{DECL, LTYPE, NAME};

const TEXT: &str = "package p;\n\
import java.util.List;\n\
class A<T extends Comparable<T>> extends B implements Runnable {\n\
  List<T> items;\n\
  A(int size) {}\n\
  <E> E first(List<? extends E> list, String... rest) throws Exception {\n\
    int n = list.size();\n\
    for (String s : rest) { n += s.length(); }\n\
    java.util.function.Function<String, Integer> f = x -> x.length() + n;\n\
    return items == null ? null : list.get(n);\n\
  }\n\
  public void run() {}\n\
  enum Kind { ONE }\n\
}\n";

fn facts(kind: &str) -> Vec<(String, String)> {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.String",
        "java.lang.Integer",
        "java.lang.Comparable",
        "java.lang.Runnable",
        "java.lang.Exception",
        "java.util.List",
        "java.util.function.Function",
        "p.B",
    ] {
        classes.add_class(class);
    }
    let sources = [Source {
        path: "/src/p/A.java".into(),
        text: TEXT.into(),
    }];
    let mut found: Vec<(String, String)> = native_facts(&sources, &mut classes)
        .into_iter()
        .filter(|f| f.kind == kind)
        .inspect(|f| assert_eq!(f.file, "/src/p/A.java"))
        .map(|f| (f.key, f.value))
        .collect();
    found.sort();
    found
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = expected
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    pairs.sort();
    pairs
}

/// The byte offset where the `nth` (from 0) whole-word `word` of the text starts.
fn at(word: &str, nth: usize) -> String {
    let bytes = TEXT.as_bytes();
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    TEXT.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            (i == 0 || !ident(bytes[i - 1])) && bytes.get(i + word.len()).is_none_or(|&b| !ident(b))
        })
        .nth(nth)
        .expect("word")
        .to_string()
}

#[test]
fn declarations_are_keyed_by_binary_name_and_member() {
    assert_eq!(
        facts(DECL),
        pairs(&[
            ("p.A#extends.0", "p.B"),
            ("p.A#implements.0", "java.lang.Runnable"),
            ("p.A#T.bound.0", "java.lang.Comparable<T>"),
            ("p.A#items", "java.util.List<T>"),
            ("p.A#<init>@0.param.0", "int"),
            ("p.A#first@0.return", "E"),
            ("p.A#first@0.param.0", "java.util.List<? extends E>"),
            ("p.A#first@0.param.1", "java.lang.String[]"),
            ("p.A#first@0.throws.0", "java.lang.Exception"),
            ("p.A#run@0.return", "void"),
            ("p.A$Kind#ONE", "p.A$Kind"),
        ])
    );
}

#[test]
fn locals_declare_their_types_where_their_names_are() {
    assert_eq!(
        facts(LTYPE),
        pairs(&[
            (&at("n", 0), "int"),
            (&at("s", 0), "java.lang.String"),
            (
                &at("f", 0),
                "java.util.function.Function<java.lang.String,java.lang.Integer>"
            ),
        ]),
        "method parameters are declarations' facts, an untyped lambda parameter has none"
    );
}

#[test]
fn names_point_at_the_variables_they_use() {
    assert_eq!(
        facts(NAME),
        pairs(&[
            (&at("list", 1), &at("list", 0)),
            (&at("n", 1), &at("n", 0)),
            (&at("rest", 1), &at("rest", 0)),
            (&at("s", 1), &at("s", 0)),
            (&at("x", 1), &at("x", 0)),
            (&at("n", 2), &at("n", 0)),
            (&at("list", 2), &at("list", 0)),
            (&at("n", 3), &at("n", 0)),
        ]),
        "a field (items) is outside: no fact"
    );
}
