use serde_json::json;

use devforge_base::Result;
use serde_json::Value;

/// What `analyze` answers in a project without schemas.
fn analyze(args: Value) -> Result<Value> {
    super::analyze(&super::read(args)?, Vec::new)
}

#[test]
fn analyze_answers_the_structure_of_the_text() {
    let answer =
        analyze(json!({"path": "/p/pom.xml", "version": 1, "text": "<a>x</a>"})).expect("answers");
    assert_eq!(answer["pairs"], json!([{"open": [1, 2], "close": [6, 7]}]));
    assert_eq!(answer["outline"][0]["detail"], "x");
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn analyze_refuses_arguments_without_text() {
    let error = analyze(json!({"path": "/p/a.xml"})).expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn a_document_is_checked_by_a_schema_once_it_is_well_formed() {
    use devforge_xml_ide::schema::File;
    let schema = "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'>\
                  <xs:element name='a' type='xs:int'/></xs:schema>";
    let path = std::path::Path::new("/p/a.xsd");
    let keys = |text: &str| {
        let args = json!({ "path": "/p/a.xml", "text": text });
        let files = || vec![std::sync::Arc::new(File::new(path, schema))];
        let answer = super::analyze(&super::read(args).expect("args"), files).expect("answer");
        let all = answer["diagnostics"].as_array().expect("list").iter();
        all.map(|d| d["key"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
    };
    let given =
        "xmlns:x='http://www.w3.org/2001/XMLSchema-instance' x:noNamespaceSchemaLocation='a.xsd'";
    assert_eq!(keys(&format!("<a {given}>x</a>")), ["xml.schema.integer"]);
    assert_eq!(keys(&format!("<a {given}>1</a>")), Vec::<String>::new());
    assert_eq!(keys(&format!("<a {given}>x")), ["xml.unclosed"]);
    assert_eq!(keys("<a>x</a>"), Vec::<String>::new());
    assert!(super::is_schema("A.XSD") && !super::is_schema("xsd"));
}

/// The string literals in Rust files under `dir` (tests aside) that start with `xml.`.
fn codes_in(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            codes_in(&path, out);
            continue;
        }
        let name = path.to_string_lossy();
        if !name.ends_with(".rs") || name.ends_with("_test.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            if piece.starts_with("xml.") && piece.len() > 4 && !piece.contains(' ') {
                out.push(piece.to_string());
            }
        }
    }
}

#[test]
fn every_problem_the_front_end_reports_has_an_english_message() {
    let xml = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let mut codes = Vec::new();
    codes_in(&xml.join("xml-parser/src"), &mut codes);
    codes_in(&xml.join("xml-ide/src"), &mut codes);
    assert!(codes.len() > 10, "found the codes: {codes:?}");
    for code in codes {
        assert!(
            messages.contains_key(&code),
            "no English message for {code}"
        );
    }
}

#[test]
fn a_file_is_formatted_or_says_why_not() {
    let indent = super::indent(&serde_json::Map::new());
    let format =
        |text: &str| super::format(serde_json::json!({ "text": text }), indent).expect("answer");
    assert_eq!(
        format("<a><b/></a>"),
        serde_json::json!({ "text": "<a>\n    <b/>\n</a>\n" })
    );
    assert_eq!(
        format("<a>"),
        serde_json::json!({ "reason": "xml.format.syntax-errors" })
    );
}
