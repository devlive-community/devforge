use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{LanguageServer, ServerCommand, ServerEvents, ServerOptions};
use crate::fixture::fake_server;
use crate::sync::{Change, SyncedDocument, sync_kind};

const WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Heard {
    notifications: Mutex<Vec<(String, Value)>>,
    exited: Mutex<bool>,
}

impl ServerEvents for Heard {
    fn notification(&self, method: &str, params: Value) {
        self.notifications
            .lock()
            .expect("heard")
            .push((method.to_string(), params));
    }

    fn configuration(&self, items: &[Value]) -> Vec<Value> {
        items
            .iter()
            .map(|item| json!({ "for": item["section"] }))
            .collect()
    }

    fn exited(&self) {
        *self.exited.lock().expect("exited") = true;
    }
}

impl Heard {
    /// The params of the last `method` heard once `ready` holds for them.
    fn wait_for(&self, method: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let found = self
                .notifications
                .lock()
                .expect("heard")
                .iter()
                .rev()
                .find(|(m, _)| m == method)
                .map(|(_, p)| p.clone());
            if let Some(params) = found
                && ready(&params)
            {
                return params;
            }
            assert!(Instant::now() < deadline, "no {method}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn options(root: &std::path::Path, initialization: Value) -> ServerOptions {
    ServerOptions {
        name: "fake".into(),
        command: ServerCommand {
            program: fake_server().to_path_buf(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: root.to_path_buf(),
        },
        root: root.to_path_buf(),
        folders: Vec::new(),
        initialization_options: initialization,
        start_timeout: WAIT,
    }
}

#[test]
fn a_server_follows_documents_and_answers() {
    let temp = tempfile::tempdir().expect("temp");
    let heard = Arc::new(Heard::default());
    let server =
        LanguageServer::start(&options(temp.path(), json!({})), heard.clone()).expect("start");
    let kind = sync_kind(server.capabilities());
    assert_eq!(server.root(), temp.path());

    let uri = crate::uri::file_uri(&temp.path().join("a.txt"));
    let mut document =
        SyncedDocument::new(uri.clone(), "text".into(), 1, "let é = 1;\nTODO".into());
    server
        .notify("textDocument/didOpen", document.open_params())
        .expect("open");
    let published = heard.wait_for("textDocument/publishDiagnostics", |p| p["version"] == 1);
    assert_eq!(
        crate::features::diagnostics(&document, &published)[0].from,
        11
    );

    let changes = [
        Change {
            from: 4,
            to: 5,
            insert: "value".into(),
        },
        Change {
            from: 11,
            to: 11,
            insert: "x TODO ".into(),
        },
    ];
    let params = document
        .change(2, &changes, kind)
        .expect("change")
        .expect("params");
    server
        .notify("textDocument/didChange", params)
        .expect("change");
    let published = heard.wait_for("textDocument/publishDiagnostics", |p| p["version"] == 2);
    assert_eq!(published["diagnostics"].as_array().map(Vec::len), Some(2));
    let text = server
        .request("fake/text", json!({ "uri": uri }), WAIT)
        .expect("text");
    assert_eq!(text, json!(document.text()));

    let at = document.text().find("value").expect("value") + 2;
    let hover = server
        .request(
            "textDocument/hover",
            crate::features::position_params(&document, at),
            WAIT,
        )
        .expect("hover");
    assert_eq!(
        crate::features::hover(&document, &hover)
            .expect("hover")
            .markdown,
        "**value**"
    );
    let found = server
        .request(
            "textDocument/definition",
            crate::features::position_params(&document, at),
            WAIT,
        )
        .expect("definition");
    assert_eq!(crate::features::targets(&found)[0].range.start.character, 4);

    assert_eq!(
        server
            .request("fake/config", Value::Null, WAIT)
            .expect("config"),
        json!([{ "for": "fake" }, { "for": "other" }])
    );
    server.shutdown();
    assert!(!server.is_running());
    assert!(*heard.exited.lock().expect("exited"));
    let after = server
        .request("fake/text", json!({}), WAIT)
        .expect_err("gone");
    assert_eq!(after.code(), "lsp.exited");
}

#[test]
fn a_request_that_takes_too_long_is_cancelled() {
    let temp = tempfile::tempdir().expect("temp");
    let server = LanguageServer::start(&options(temp.path(), json!({})), Arc::new(super::Unheard))
        .expect("start");
    let error = server
        .request("fake/slow", Value::Null, Duration::from_millis(100))
        .expect_err("slow");
    assert_eq!(error.code(), "lsp.timeout");
    let error = server
        .request("fake/nothing", Value::Null, WAIT)
        .expect_err("unknown");
    assert_eq!(error.code(), "lsp.request-failed");
    assert!(server.is_running());
}

#[test]
fn a_server_that_cannot_start_says_why() {
    let temp = tempfile::tempdir().expect("temp");
    let error = LanguageServer::start(
        &options(temp.path(), json!({ "fail": true })),
        Arc::new(super::Unheard),
    )
    .expect_err("fails");
    assert_eq!(error.code(), "lsp.initialize-failed");
    let mut missing = options(temp.path(), json!({}));
    missing.command.program = temp.path().join("no-such-server");
    let error = LanguageServer::start(&missing, Arc::new(super::Unheard)).expect_err("missing");
    assert_eq!(error.code(), "lsp.spawn-failed");
}
