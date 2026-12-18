use serde_json::json;

use devforge_java_format::JavaStyle;

use super::{analyze, format, index, style, template_contexts};

#[test]
fn format_answers_the_formatted_text_or_why_not() {
    let style = JavaStyle::default();
    let answer = format(
        json!({"path": "/p/A.java", "text": "class A{int x;}"}),
        &style,
    )
    .expect("answers");
    assert_eq!(answer, json!({"text": "class A {\n    int x;\n}\n"}));
    let answer = format(json!({"path": "/p/A.java", "text": "class A{"}), &style).expect("answers");
    assert_eq!(answer, json!({"reason": "java.format.syntax-errors"}));
}

#[test]
fn index_answers_the_keys_of_the_stub_indexes() {
    let answer =
        index(json!({"path": "/p/src/Main.java", "text": "void main() {}"})).expect("answers");
    assert_eq!(
        answer["java.classes"],
        json!({ "Main": [] }),
        "the implicit class of Main.java"
    );
    assert_eq!(answer["java.members"], json!({ "main": [5] }));
    let answer = index(json!({"path": "/p/A.java", "text": "package p; @Deprecated class A {}"}))
        .expect("answers");
    assert_eq!(answer["java.qualified"], json!({ "p.A": [29] }));
    assert_eq!(answer["java.annotations"], json!({ "Deprecated": [29] }));
    let error = index(json!({"text": "class A {}"})).expect_err("no path");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn the_code_style_comes_from_the_settings_within_bounds() {
    let values = json!({
        "java.indentSize": 2,
        "java.continuationIndentSize": 99,
        "java.useTabs": true,
        "java.lineWidth": "wide",
    });
    let style = style(values.as_object().expect("object"));
    assert_eq!(
        style,
        JavaStyle {
            indent: 2,
            continuation_indent: 32,
            use_tabs: true,
            line_width: 120,
            keep_blank_lines: 2,
        }
    );
}

#[test]
fn analyze_answers_the_structure_of_the_text() {
    let answer =
        analyze(json!({"path": "/p/A.java", "version": 3, "text": "class A {}"})).expect("answers");
    assert_eq!(answer["pairs"], json!([{"open": [8, 9], "close": [9, 10]}]));
    assert_eq!(
        answer["highlights"],
        json!([{"style": "keyword", "spans": [0, 5]}])
    );
    assert_eq!(answer["folds"], json!([]));
}

#[test]
fn analyze_refuses_arguments_without_text() {
    let error = analyze(json!({"path": "/p/A.java"})).expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}

/// The string literals in Rust files under `dir` (tests aside) that start with `prefix`.
fn codes_in(dir: &std::path::Path, prefix: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            codes_in(&path, prefix, out);
            continue;
        }
        let name = path.to_string_lossy();
        if !name.ends_with(".rs") || name.ends_with("_test.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            if piece.starts_with(prefix) && !piece.ends_with('.') {
                out.push(piece.to_string());
            }
        }
    }
}

#[test]
fn every_problem_the_front_end_reports_has_an_english_message() {
    let java = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let mut codes = vec![
        "syntax.expected".to_string(),
        "syntax.unexpected".to_string(),
        "java.parse.expected-name".to_string(),
    ];
    codes_in(&java.join("java-lexer/src"), "java.lex.", &mut codes);
    codes_in(&java.join("java-parser/src"), "java.parse.", &mut codes);
    codes_in(&java.join("java-format/src"), "java.format.", &mut codes);
    assert!(codes.len() > 20, "found the codes: {codes:?}");
    for code in codes {
        assert!(
            messages.contains_key(&code),
            "no English message for {code}"
        );
    }
}

#[test]
fn template_contexts_answer_where_an_abbreviation_stands() {
    let text = "class A { void m() { sout } }";
    let args = json!({"path": "A.java", "version": 1, "text": text, "offset": 21});
    assert_eq!(
        template_contexts(args).expect("contexts"),
        json!(["statement"])
    );
    let error = template_contexts(json!({"text": text})).expect_err("no offset");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn analyze_marks_the_pieces_injectors_ask_for() {
    let args = serde_json::json!({
        "text": "import a.Query;\nclass A { @Query(\"select 1\") void f(); }\n",
        "injectors": [{ "language": "jpql", "place": "annotation", "pattern": "a.Query" }],
    });
    let navigation = super::navigation::Navigation::default();
    let answer = super::analyze_in(args, &navigation).expect("analyze");
    assert_eq!(answer["injections"][0]["language"], "jpql");
    assert_eq!(
        answer["injections"][0]["pieces"],
        serde_json::json!([[34, 42]])
    );
}
