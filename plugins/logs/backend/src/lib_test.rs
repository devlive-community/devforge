use std::time::{Duration, Instant};

use serde_json::json;

use super::LogsPlugin;

#[test]
fn a_window_opens_filters_and_reads_one_file() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("app.log");
    std::fs::write(&path, "INFO a\nERROR b\n\tat x\nINFO c\n").expect("write");
    let plugin = LogsPlugin::default();
    let ask = |method: &str, params| plugin.handle(None, "w", method, params);
    let state = ask("open", json!({ "path": path })).expect("open");
    assert_eq!(
        (&state["name"], &state["lines"]),
        (&json!("app.log"), &json!(4))
    );
    let answer = ask(
        "filter",
        json!({ "least": "none", "text": "(", "regex": true }),
    );
    assert_eq!(answer.expect_err("pattern").code(), "logs.bad-pattern");
    let filtered =
        ask("filter", json!({ "least": "error", "text": "", "line": 3 })).expect("filter");
    assert_eq!(
        (&filtered["state"]["shown"], &filtered["place"]),
        (&json!(2), &json!(2))
    );
    let rows = ask("rows", json!({ "from": 0, "count": 10 })).expect("rows");
    assert_eq!(rows["version"], filtered["state"]["version"]);
    assert_eq!(rows["rows"][1]["text"], "\tat x");
    // What is written later comes by itself.
    std::fs::write(&path, "INFO a\nERROR b\n\tat x\nINFO c\nERROR d\n").expect("write");
    let since = Instant::now();
    while ask("rows", json!({ "from": 2, "count": 1 })).expect("rows")["rows"][0]["text"]
        != "ERROR d"
    {
        assert!(since.elapsed() < Duration::from_secs(10), "not followed");
        std::thread::sleep(Duration::from_millis(50));
    }
    ask("close", json!(null)).expect("close");
    let gone = ask("rows", json!({ "from": 0, "count": 1 })).expect_err("closed");
    assert_eq!(gone.code(), "logs.closed");
}
