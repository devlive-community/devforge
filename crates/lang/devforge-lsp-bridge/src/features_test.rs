use std::path::PathBuf;

use serde_json::json;

use super::{
    call_items, completion_params, completions, diagnostics, hierarchy_items, hover,
    inlay_hint_params, inlay_hints, markdown, outline, plain_snippet, signature_help,
    signature_help_params, signature_triggers, symbol_kind, targets, trigger_characters,
};
use crate::sync::SyncedDocument;

fn document(text: &str) -> SyncedDocument {
    SyncedDocument::new("file:///p/a.rs".into(), "rust".into(), 3, text.into())
}

fn range(l1: u32, c1: u32, l2: u32, c2: u32) -> serde_json::Value {
    json!({ "start": { "line": l1, "character": c1 }, "end": { "line": l2, "character": c2 } })
}

#[test]
fn completions_replace_the_word_typed_unless_they_say_otherwise() {
    let doc = document("fn main() {\n    let x = vé.pri\n}");
    // After "pri" on line 1.
    let offset = 12 + 18;
    let params = completion_params(&doc, offset, Some("."));
    assert_eq!(params["position"], json!({ "line": 1, "character": 18 }));
    assert_eq!(params["context"]["triggerCharacter"], ".");
    let answer = json!({ "isIncomplete": true, "items": [
        { "label": "print", "kind": 2, "detail": "fn()", "sortText": "b",
          "documentation": { "kind": "markdown", "value": "Prints." } },
        { "label": "println!", "insertTextFormat": 2, "insertText": "println!(${1:fmt})$0",
          "tags": [1], "kind": 99 },
        { "label": "private", "textEdit": { "range": range(1, 15, 1, 18), "newText": "priv" },
          "additionalTextEdits": [{ "range": range(0, 0, 0, 0), "newText": "use x;\n" }] },
    ] });
    let got = completions(&doc, offset, &answer);
    assert!(got.incomplete);
    let print = &got.items[0];
    assert_eq!(
        (print.from, print.to, print.insert.as_str()),
        (offset - 3, offset, "print")
    );
    assert_eq!(print.kind, Some("method"));
    assert_eq!(print.documentation.as_deref(), Some("Prints."));
    assert_eq!(print.sort, "b");
    let macro_item = &got.items[1];
    assert_eq!(macro_item.insert, "println!(fmt)");
    assert_eq!(macro_item.select, Some((9, 12)));
    assert!(macro_item.deprecated);
    assert_eq!(macro_item.kind, None);
    let private = &got.items[2];
    assert_eq!((private.from, private.to), (offset - 3, offset));
    assert_eq!(private.additional_edits[0].insert, "use x;\n");
    assert_eq!(completions(&doc, offset, &json!(null)).items, Vec::new());
}

#[test]
fn a_list_can_give_every_item_its_range() {
    let doc = document("ab");
    let answer = json!({ "itemDefaults": { "editRange": range(0, 0, 0, 2) },
                         "items": [{ "label": "abc" }] });
    let got = completions(&doc, 2, &answer);
    assert_eq!((got.items[0].from, got.items[0].to), (0, 2));
}

#[test]
fn snippets_become_plain_text() {
    assert_eq!(
        plain_snippet("for ${1:i} in ${2:iter} {\n\t$0\n}"),
        ("for i in iter {\n\t\n}".into(), Some((4, 5)))
    );
    assert_eq!(
        plain_snippet("${1|public,private|} \\$x"),
        ("public $x".into(), Some((0, 6)))
    );
    assert_eq!(plain_snippet("${1:a ${2:b}}"), ("a b".into(), Some((0, 3))));
    // A method's cursor goes between its parentheses, counted as the page counts.
    assert_eq!(plain_snippet("值𝄞(${0});"), ("值𝄞();".into(), Some((4, 4))));
    assert_eq!(plain_snippet("size()"), ("size()".into(), None));
}

#[test]
fn hovers_are_markdown() {
    let doc = document("let x = 1;");
    let answer = json!({
        "contents": [{ "language": "rust", "value": "let x: i32" }, "A number."],
        "range": range(0, 4, 0, 5),
    });
    let shown = hover(&doc, &answer).expect("hover");
    assert_eq!(
        shown.markdown,
        "```rust\nlet x: i32\n```\n\n---\n\nA number."
    );
    assert_eq!((shown.from, shown.to), (Some(4), Some(5)));
    assert_eq!(hover(&doc, &json!({ "contents": "" })), None);
    assert_eq!(
        markdown(&json!({ "kind": "plaintext", "value": "a<b" })).as_deref(),
        Some("```\na<b\n```")
    );
}

#[test]
fn definitions_are_places_in_files() {
    let location = json!({ "uri": "file:///p/b.rs", "range": range(3, 1, 3, 4) });
    let link = json!({ "targetUri": "file:///p/c.rs", "targetRange": range(0, 0, 9, 0),
                       "targetSelectionRange": range(2, 3, 2, 6) });
    let found = targets(
        &json!([location, link, { "uri": "jdt://contents/a.jar/p/A.class?=x", "range": range(0, 0, 0, 0) }, { "uri": "not a uri", "range": range(0, 0, 0, 0) }]),
    );
    assert_eq!(
        found.len(),
        3,
        "a place of another scheme is kept, what is no URI is not"
    );
    assert!(found[2].path.to_string_lossy().starts_with("jdt:///"));
    assert_eq!(found[0].path, PathBuf::from("/p/b.rs"));
    assert_eq!(found[1].range.start.line, 2);
    assert_eq!(targets(&location).len(), 1);
    assert!(targets(&json!(null)).is_empty());
}

#[test]
fn diagnostics_are_ranges_of_the_document() {
    let doc = document("ab\ncd");
    let params = json!({ "uri": "file:///p/a.rs", "diagnostics": [
        { "range": range(1, 0, 1, 2), "severity": 2, "message": "odd", "source": "x", "code": 7 },
        { "range": range(0, 1, 0, 1), "message": "bad" },
    ] });
    let found = diagnostics(&doc, &params);
    assert_eq!(
        (found[0].from, found[0].to, found[0].severity),
        (3, 5, "warning")
    );
    assert_eq!(found[0].code.as_deref(), Some("7"));
    assert_eq!(found[1].severity, "error");
    assert_eq!(
        trigger_characters(&json!({ "completionProvider": { "triggerCharacters": [".", ":"] } })),
        [".", ":"]
    );
}

#[test]
fn hierarchy_items_keep_the_server_item_and_place_the_calls() {
    let item = |name: &str, uri: &str| {
        json!({
            "name": name, "kind": 6, "detail": "d", "uri": uri,
            "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 3, "character": 1 } },
            "selectionRange": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 7 } },
        })
    };
    let items = hierarchy_items(&json!([item("run", "file:///a/A.java")]), "jdt");
    assert_eq!(items[0].kind, "method");
    assert_eq!(
        items[0].target.as_ref().map(|t| t.range.start.character),
        Some(4)
    );
    assert_eq!(items[0].data["name"], json!("run"));
    assert_eq!(items[0].provider, "jdt");

    let range =
        json!({ "start": { "line": 9, "character": 2 }, "end": { "line": 9, "character": 5 } });
    let incoming = call_items(
        &json!([{ "from": item("caller", "file:///a/B.java"), "fromRanges": [range] }]),
        "jdt",
        true,
        Some(std::path::Path::new("/a/A.java")),
    );
    assert_eq!(
        incoming[0].calls[0].path,
        std::path::PathBuf::from("/a/B.java"),
        "in the caller"
    );
    let outgoing = call_items(
        &json!([{ "to": item("callee", "file:///a/C.java"), "fromRanges": [range] }]),
        "jdt",
        false,
        Some(std::path::Path::new("/a/A.java")),
    );
    assert_eq!(
        outgoing[0].calls[0].path,
        std::path::PathBuf::from("/a/A.java"),
        "in the item asked about"
    );
    assert_eq!(symbol_kind(&json!(11)), "interface");
    assert_eq!(symbol_kind(&json!(99)), "object");
}

#[test]
fn signature_help_finds_each_parameter_in_its_label() {
    let doc = document("f(1, ");
    let params = signature_help_params(&doc, 5, Some(","));
    assert_eq!(params["context"]["triggerCharacter"], json!(","));
    let help = signature_help(&json!({
        "activeSignature": 7,
        "activeParameter": 1,
        "signatures": [
            { "label": "f(int a, int b)", "parameters": [{ "label": "int a" }, { "label": [9, 14] }],
              "documentation": { "kind": "markdown", "value": "Adds." } },
            { "label": "f(é a, é a)", "parameters": [{ "label": "é a" }, { "label": "é a" }],
              "activeParameter": 0 },
        ],
    }))
    .expect("help");
    assert_eq!(help.active, 1, "kept among the signatures");
    assert_eq!(help.signatures[0].parameters, [[2, 7], [9, 14]]);
    assert_eq!(help.signatures[0].documentation.as_deref(), Some("Adds."));
    assert_eq!(help.signatures[0].active_parameter, Some(1));
    // The second of two equal labels is the one after the first.
    assert_eq!(help.signatures[1].parameters, [[2, 5], [7, 10]]);
    assert_eq!(help.signatures[1].active_parameter, Some(0));
    assert_eq!(signature_help(&json!({ "signatures": [] })), None);
    assert_eq!(
        signature_triggers(&json!({ "signatureHelpProvider": {
            "triggerCharacters": ["("], "retriggerCharacters": [","] } })),
        ["(", ","]
    );
}

#[test]
fn inlay_hints_join_their_label_parts() {
    let doc = document("ab\ncdé f");
    let params = inlay_hint_params(&doc, 0, 9);
    assert_eq!(
        params["range"],
        range(0, 0, 1, 5),
        "past the end is the end"
    );
    let hints = inlay_hints(
        &doc,
        &json!([
            { "position": { "line": 1, "character": 3 }, "label": "x:", "kind": 2, "paddingRight": true },
            { "position": { "line": 0, "character": 2 }, "label": [{ "value": ": " }, { "value": "int" }], "kind": 1 },
            { "position": { "line": 0, "character": 0 }, "label": " " },
        ]),
    );
    assert_eq!(hints.len(), 2);
    assert_eq!(
        (hints[0].offset, hints[0].kind, hints[0].pad_right),
        (6, "parameter", true)
    );
    assert_eq!((hints[1].label.as_str(), hints[1].kind), (": int", "type"));
}

#[test]
fn workspace_edits_read_document_changes_or_changes() {
    use super::{FileEdit, workspace_edit};
    let r = |l, c1, c2| crate::lines::Range {
        start: crate::lines::Position {
            line: l,
            character: c1,
        },
        end: crate::lines::Position {
            line: l,
            character: c2,
        },
    };
    let changes = json!({ "changes": {
        "file:///p/B.java": [{ "range": range(1, 0, 1, 3), "newText": "Bar" }],
        "file:///p/A.java": [{ "range": range(0, 6, 0, 9), "newText": "Bar" }]
    } });
    assert_eq!(
        workspace_edit(&changes),
        [
            FileEdit::Edit {
                path: PathBuf::from("/p/A.java"),
                edits: vec![(r(0, 6, 9), "Bar".into())]
            },
            FileEdit::Edit {
                path: PathBuf::from("/p/B.java"),
                edits: vec![(r(1, 0, 3), "Bar".into())]
            },
        ]
    );
    let document_changes = json!({ "documentChanges": [
        { "textDocument": { "uri": "file:///p/A.java", "version": 3 }, "edits": [{ "range": range(0, 6, 0, 9), "newText": "Bar" }] },
        { "kind": "rename", "oldUri": "file:///p/A.java", "newUri": "file:///p/Bar.java" },
        { "kind": "delete", "uri": "jdt://contents/x" }
    ] });
    assert_eq!(
        workspace_edit(&document_changes),
        [
            FileEdit::Edit {
                path: PathBuf::from("/p/A.java"),
                edits: vec![(r(0, 6, 9), "Bar".into())]
            },
            FileEdit::Rename {
                from: PathBuf::from("/p/A.java"),
                to: PathBuf::from("/p/Bar.java")
            },
        ]
    );
}

#[test]
fn an_outline_keeps_the_nesting_of_document_symbols() {
    // "é" is one unit of UTF-16 and two bytes.
    let doc = document("// é\nclass A:\n  def b(self): 1\nx = 1\n");
    let items = outline(
        &doc,
        &json!([
            { "name": "x", "kind": 13, "range": range(3, 0, 3, 5), "selectionRange": range(3, 0, 3, 1) },
            { "name": "A", "kind": 5, "range": range(0, 0, 2, 16), "selectionRange": range(1, 6, 1, 7),
              "children": [{ "name": "b", "detail": "(self)\n ", "kind": 6,
                "range": range(2, 2, 2, 16), "selectionRange": range(2, 6, 2, 7) }] },
            { "name": " ", "kind": 13, "range": range(3, 0, 3, 5), "selectionRange": range(3, 0, 3, 1) },
        ]),
    );
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        ["A", "x"],
        "in the order of the text, without the nameless"
    );
    assert_eq!((items[0].from, items[0].at, items[0].to), (0, 11, 30));
    let method = &items[0].children[0];
    assert_eq!((method.kind, method.at), ("method", 20));
    assert_eq!(method.detail.as_deref(), Some("(self)"));
    assert!(outline(&doc, &json!(null)).is_empty());
}

#[test]
fn an_outline_of_flat_symbols_nests_them_by_their_ranges() {
    let doc = document("a {\n b {\n  c\n }\n d\n}\ne\n");
    let at = |l1, c1, l2, c2| json!({ "uri": "file:///p/a.rs", "range": range(l1, c1, l2, c2) });
    let items = outline(
        &doc,
        &json!([
            { "name": "c", "kind": 13, "location": at(2, 2, 2, 3) },
            { "name": "e", "kind": 13, "location": at(6, 0, 6, 1) },
            { "name": "d", "kind": 13, "location": at(4, 1, 4, 2) },
            { "name": "a", "kind": 5, "location": at(0, 0, 5, 1) },
            { "name": "b", "kind": 6, "location": at(1, 1, 3, 2) },
        ]),
    );
    let shown = |items: &[super::OutlineItem]| -> Vec<String> {
        items.iter().map(|i| i.name.clone()).collect()
    };
    assert_eq!(shown(&items), ["a", "e"]);
    assert_eq!(shown(&items[0].children), ["b", "d"]);
    assert_eq!(shown(&items[0].children[0].children), ["c"]);
}
