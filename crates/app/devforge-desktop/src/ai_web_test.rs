use std::path::Path;
use std::sync::Mutex;

use devforge_ai::Ignore;
use devforge_base::CancellationToken;

use super::*;

fn run(tool: &dyn AgentTool, value: &Value) -> Result<ToolAnswer> {
    tool.run(
        &ToolCx {
            root: Path::new("/"),
            ignore: &Ignore::default(),
            token: &CancellationToken::new(),
            open_text: &|_| None,
            tell: &|_| {},
            sandbox: devforge_ai::Confinement::default(),
        },
        value,
    )
}

fn serving(kind: &'static str, text: &'static str) -> Arc<Get> {
    Arc::new(move |_, _| {
        Ok(Page {
            content_type: Some(kind.into()),
            text: text.into(),
        })
    })
}

#[test]
fn a_page_becomes_its_text() {
    let html = "<!DOCTYPE html><html><head><title>A &amp; B</title><style>p{}</style></head>\
        <body><nav>Menu</nav><h2>Use</h2><p>One<br/>two &lt;three&gt; &#65;&#x42; &unknown;</p>\
        <script>if (a < b) alert('no')</script><!-- <p>gone</p> --><ul><li>x</li><li>y</li></ul>\
        <pre>a {\n  b\n}</pre>1 < 2</body></html>";
    assert_eq!(
        text_of(html),
        "A & B\n## Use\n\nOne\ntwo <three> AB &unknown;\n\n- x\n\n- y\n\na {\n  b\n}\n1 < 2"
    );
    assert_eq!(text_of("no tags"), "no tags");
    assert_eq!(text_of("cut <a href"), "cut");
}

#[test]
fn pages_are_read_by_address_and_only_as_text() {
    let page = run(
        &ReadPage(serving("text/html; charset=utf-8", "<p>Hi</p>")),
        &json!({ "url": "https://example.com" }),
    );
    assert_eq!(page.expect("page").text, "Hi");
    let plain = run(
        &ReadPage(serving("application/json", "{\"a\": \"<p>\"}")),
        &json!({ "url": "https://example.com/a.json" }),
    );
    assert_eq!(plain.expect("json").text, "{\"a\": \"<p>\"}");
    let image = run(
        &ReadPage(serving("image/png", "")),
        &json!({ "url": "https://example.com/a.png" }),
    );
    assert_eq!(image.expect_err("image").code(), "ai.web-binary");
    for url in [
        "file:///etc/passwd",
        "ftp://a",
        "example.com",
        "https://a b",
    ] {
        let refused = run(&ReadPage(serving("text/html", "")), &json!({ "url": url }));
        assert_eq!(refused.expect_err(url).code(), "ai.web-address");
    }
}

#[test]
fn a_search_asks_the_service_of_the_settings() {
    let asked = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&asked);
    let tool = |url: &'static str, text: &'static str| SearchWeb {
        get: {
            let seen = Arc::clone(&seen);
            Arc::new(move |url: &str, _| {
                *seen.lock().expect("url") = url.to_string();
                Ok(Page {
                    content_type: None,
                    text: text.into(),
                })
            })
        },
        url: Box::new(move || url.to_string()),
    };
    assert!(!tool(" ", "").available());
    let found = tool(
        "https://search.example/search",
        r#"{"results": [{"title": "T", "url": "https://t", "content": " about "}]}"#,
    );
    assert!(found.available());
    let answer = run(&found, &json!({ "query": "a b&c é" })).expect("found");
    assert_eq!(answer.text, "- T\n  https://t\n  about");
    assert_eq!(
        *asked.lock().expect("url"),
        "https://search.example/search?q=a%20b%26c%20%C3%A9&format=json"
    );
    let error = run(&tool("https://s", "<html>"), &json!({ "query": "a" }));
    assert_eq!(error.expect_err("html").code(), "ai.search-answer");
}
