//! Drawing a page needs a browser: the click tests do it.

use super::*;

#[test]
fn only_pages_of_this_computer_are_looked_at() {
    let to = |url: &str| local(url).map_err(|e| e.code().to_string());
    assert_eq!(
        to("http://localhost:5173/a?b"),
        Ok(("localhost".into(), 5173))
    );
    assert_eq!(to("https://shop.localhost"), Ok(("localhost".into(), 443)));
    assert_eq!(to("http://127.0.0.1#x"), Ok(("127.0.0.1".into(), 80)));
    assert_eq!(to("http://[::1]:80/"), Ok(("::1".into(), 80)));
    assert_eq!(to("http://[::1]/"), Ok(("::1".into(), 80)));
    for url in [
        "http://example.com",
        "http://localhost.example.com",
        "http://localhost@example.com",
        "http://localhost:80@example.com/",
        "http://example.com\\.localhost",
        "http://example.com\\@localhost",
        "file:///etc/passwd",
        "--help",
        "http://169.254.169.254/",
    ] {
        assert_eq!(to(url), Err("ai.tool-page-not-local".into()), "{url}");
    }
}

#[test]
fn what_happens_in_the_page_is_heard() {
    let mut seen = Seen::default();
    seen.hear("Network.requestWillBeSent", &json!({ "requestId": "1" }));
    seen.hear("Network.requestWillBeSent", &json!({ "requestId": "2" }));
    seen.hear("Network.loadingFailed", &json!({ "requestId": "1" }));
    assert_eq!(seen.asked, HashSet::from(["2".to_string()]));
    seen.hear("Page.loadEventFired", &json!({}));
    assert!(seen.loaded);
    let args = json!([{ "value": "total" }, { "value": 42 }, { "description": "Array(2)" }]);
    seen.hear(
        "Runtime.consoleAPICalled",
        &json!({ "type": "warning", "args": args }),
    );
    seen.hear(
        "Runtime.exceptionThrown",
        &json!({ "exceptionDetails": { "text": "Uncaught", "exception": { "description": "Error: boom" } } }),
    );
    let entry = json!({ "level": "error", "text": "404", "url": "http://localhost/x" });
    seen.hear("Log.entryAdded", &json!({ "entry": entry }));
    assert_eq!(
        seen.console,
        [
            "warning: total 42 Array(2)",
            "exception: Error: boom",
            "error: 404 http://localhost/x"
        ]
    );
}

#[test]
fn a_garbled_page_is_told_with_its_cause() {
    assert_eq!(garbled(&Value::Null), None);
    let mut found = json!({ "encoding": "GBK", "sample": "x", "tag": "head", "lost": "<meta" });
    let told = garbled(&found).expect("told");
    assert!(told.contains("Write <head>."), "{told}");
    found["tag"] = Value::Null;
    let told = garbled(&found).expect("told");
    assert!(told.contains("<meta charset"), "{told}");
}

#[test]
fn only_this_computer_s_cookies_are_kept() {
    let told = |domain: &str, session: bool| {
        json!({
            "name": "sid", "value": "1", "domain": domain, "path": "/", "expires": 9.5,
            "size": 4, "httpOnly": true, "secure": false, "session": session
        })
    };
    assert_eq!(cookie(&told("example.com", false)), None);
    assert_eq!(cookie(&told(".example.com", false)), None);
    let kept = cookie(&told("localhost", false)).expect("kept");
    assert_eq!(
        (&kept["expires"], &kept["size"]),
        (&json!(9.5), &Value::Null)
    );
    let session = cookie(&told("127.0.0.1", true)).expect("kept");
    assert_eq!(session["expires"], Value::Null);
}

#[test]
fn a_page_is_given_only_files_of_the_project_that_may_be_read() {
    let temp = tempfile::tempdir().expect("temp");
    let root = std::fs::canonicalize(temp.path())
        .expect("real")
        .join("project");
    std::fs::create_dir(&root).expect("project");
    for file in ["project/a.png", "project/.env", "outside.txt"] {
        std::fs::write(temp.path().join(file), "x").expect("file");
    }
    let ignore = devforge_ai::Ignore::new([".env"]);
    let token = CancellationToken::new();
    let cx = ToolCx {
        root: &root,
        ignore: &ignore,
        token: &token,
        open_text: &|_| None,
        tell: &|_| {},
        sandbox: devforge_ai::Confinement::default(),
    };
    assert_eq!(given(&cx, "a.png").expect("file"), root.join("a.png"));
    for path in ["none.png", ".env", "../outside.txt", "."] {
        let refused = given(&cx, path).expect_err(path);
        assert_eq!(refused.code(), "ai.tool-not-found");
    }
}
