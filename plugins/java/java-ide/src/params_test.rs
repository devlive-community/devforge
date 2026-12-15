use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, SourceFile};

const FILES: &str = "package shop;
public class Files {
  public Files() {}
  public Files(String root, boolean create) {}
  static void copy(String path, int times, boolean force) {}
  static void copy(String path) {}
  static void log(String format, Object... args) {}
  void setName(String name) {}
  static int max(int a, int b) { return a; }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    for class in ["java.lang.Object", "java.lang.String"] {
        classes.add_class(class);
    }
    let files = Arc::new(SourceFile::parse(
        PathBuf::from("/src/shop/Files.java"),
        FILES.to_string(),
    ));
    Project::new(classes, vec![files])
}

fn file(text: &str) -> SourceFile {
    SourceFile::parse(PathBuf::from("/src/shop/Use.java"), text.to_string())
}

/// The labels of the signatures at `|` in `text`, the active one, and the parameter its
/// argument goes to as written in each label.
fn help(text: &str) -> Option<(Vec<String>, usize, Vec<Option<String>>)> {
    let offset = text.find('|').expect("cursor");
    let text = text.replace('|', "");
    let help = project().signature_help(&file(&text), offset)?;
    let labels = help.signatures.iter().map(|s| s.label.clone()).collect();
    let params = help
        .signatures
        .iter()
        .map(|s| {
            s.parameters
                .get(s.active)
                .map(|&[start, end]| s.label[start..end].to_string())
        })
        .collect();
    Some((labels, help.active, params))
}

#[test]
fn parameter_info_lists_the_overloads_and_the_argument_typed() {
    let (labels, active, params) =
        help("package shop; class Use { void f() { Files.copy(\"a\", |); } }").expect("help");
    assert_eq!(
        labels,
        [
            "copy(String path)",
            "copy(String path, int times, boolean force)"
        ]
    );
    assert_eq!(active, 1, "the one that takes two arguments");
    assert_eq!(params, [None, Some("int times".to_string())]);

    let (labels, active, _) =
        help("package shop; class Use { void f() { Files.copy(|); } }").expect("first");
    assert_eq!((labels.len(), active), (2, 0));
    let (_, _, params) =
        help("package shop; class Use { void f() { Files.copy(\"a\", /* n */ |); } }")
            .expect("after a comment");
    assert_eq!(params[1].as_deref(), Some("int times"));

    // A constructor; and a call still being typed.
    let (labels, _, params) =
        help("package shop; class Use { void f() { new Files(\"r\", | } }").expect("new");
    assert_eq!(labels, ["Files()", "Files(String root, boolean create)"]);
    assert_eq!(params[1].as_deref(), Some("boolean create"));

    let (labels, _, _) =
        help("package shop; class Use { void f() { Files.log(\"x\", 1, 2|); } }").expect("varargs");
    assert_eq!(labels, ["log(String format, Object... args)"]);

    // The innermost call.
    let (labels, _, _) = help(
        "package shop; class Use { void f() { Files.copy(String.valueOf(Files.max(1, |))); } }",
    )
    .expect("inner");
    assert_eq!(labels, ["max(int a, int b)"]);
}

#[test]
fn outside_an_argument_list_there_is_no_parameter_info() {
    assert_eq!(
        help("package shop; class Use { void f() { Files.co|py(\"a\"); } }"),
        None
    );
    assert_eq!(
        help("package shop; class Use { void f() { Files.copy(\"a\")|; } }"),
        None
    );
    assert_eq!(
        help("package shop; class Use { void f() { unknown(|); } }"),
        None
    );
}

#[test]
fn literal_arguments_get_their_parameter_name() {
    let text = "package shop; class Use { void f(Files files, String s) {
  Files.copy(\"a.txt\", -3, true);
  Files.copy(s);
  Files.copy(\"b\");
  Files.log(\"%d\", 1);
  files.setName(\"n\");
  new Files(\"r\", false);
  Files.max(s.length(), 2);
} }";
    let hints: Vec<(String, String)> = project()
        .inlay_hints(&file(text), 0, text.len())
        .into_iter()
        .map(|hint| {
            let rest = &text[hint.offset..];
            (hint.label, rest.chars().take(3).collect())
        })
        .collect();
    let expected = [
        ("path:", "\"a."),
        ("times:", "-3,"),
        ("force:", "tru"),
        // The overloads that take one argument agree on its name.
        ("path:", "\"b\""),
        ("format:", "\"%d"),
        ("root:", "\"r\""),
        ("create:", "fal"),
        ("b:", "2);"),
    ]
    .map(|(label, at)| (label.to_string(), at.to_string()));
    assert_eq!(hints, expected);

    // Only the range asked.
    let second = text.find("Files.copy(s)").expect("line");
    let some = project().inlay_hints(&file(text), second, text.len());
    assert_eq!(some.first().map(|h| h.label.as_str()), Some("path:"));
    assert_eq!(some.len(), 5);
}
