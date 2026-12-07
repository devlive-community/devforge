use std::time::Duration;

use devforge_protocol::{Frame, Message, decode, in_proc_pair};
use devforge_text::{TextRange, TextSize};

use super::{ByteDiagnostic, CHANGED, Decorations, Diagnostic, Highlight, LayerParams, Severity};
use crate::documents::Documents;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::new(start), TextSize::new(end))
}

#[test]
fn layers_arrive_in_utf16_for_the_version_they_were_made_on() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("Main.java");
    // "é" is two bytes, one UTF-16 unit; "😀" four bytes, two units.
    std::fs::write(&file, "é 😀 class").expect("write");
    let documents = Documents::new().expect("documents");
    let opened = documents.open("project-1", &file).expect("open");
    let snapshot = documents.manager().snapshot(opened.id).expect("snapshot");

    let decorations = Decorations::new();
    let (page, core) = in_proc_pair();
    decorations.listen(core);
    decorations
        .set(
            &snapshot,
            "java",
            &[(range(8, 13), "keyword".into())],
            &[ByteDiagnostic {
                range: range(3, 7),
                severity: Severity::Warning,
                message: "Emoji in source".into(),
                source: Some("java".into()),
                code: None,
            }],
        )
        .expect("set");

    let expected = LayerParams {
        id: opened.id,
        layer: "java".into(),
        version: 0,
        highlights: vec![Highlight {
            from: 5,
            to: 10,
            style: "keyword".into(),
        }],
        diagnostics: vec![Diagnostic {
            from: 2,
            to: 4,
            severity: Severity::Warning,
            message: "Emoji in source".into(),
            source: Some("java".into()),
            code: None,
        }],
    };
    assert_eq!(decorations.get(opened.id), vec![expected.clone()]);

    let frame = page
        .recv_frame(Some(Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let Frame::Text(text) = frame else {
        panic!("expected text")
    };
    let Message::Notification { method, params } = decode(&text).expect("decode") else {
        panic!("expected a notification")
    };
    assert_eq!(method, CHANGED);
    assert_eq!(
        serde_json::from_value::<LayerParams>(params).expect("params"),
        expected
    );

    // A range inside a character is refused.
    let error = decorations
        .set(&snapshot, "java", &[(range(1, 2), "x".into())], &[])
        .expect_err("inside é");
    assert_eq!(error.code(), "text.range.not-char-boundary");

    decorations.clear(opened.id, "java");
    assert!(decorations.get(opened.id).is_empty());
    decorations.clear(opened.id, "java");
}

#[test]
fn closing_the_document_drops_its_layers() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "text").expect("write");
    let documents = Documents::new().expect("documents");
    let opened = documents.open("w", &file).expect("open");
    let snapshot = documents.manager().snapshot(opened.id).expect("snapshot");
    let decorations = std::sync::Arc::new(Decorations::new());
    let forget = std::sync::Arc::clone(&decorations);
    documents.on_closed(move |id| forget.forget(id));
    decorations
        .set(&snapshot, "spell", &[(range(0, 4), "typo".into())], &[])
        .expect("set");
    documents.close("w", opened.id).expect("close");
    assert!(decorations.get(opened.id).is_empty());
}
