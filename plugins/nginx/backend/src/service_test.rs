use super::*;

/// The labels offered at the `|` of `text`.
fn offered(text: &str) -> Vec<String> {
    let offset = text.find('|').expect("a cursor");
    complete(&text.replacen('|', "", 1), offset)
        .iter()
        .map(|item| item["label"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn completes_what_fits() {
    let has = |text: &str, label: &str| offered(text).iter().any(|l| l == label);
    assert!(has("http { server { li| } }", "listen"));
    assert!(!has("http { server { li| } }", "worker_connections"));
    assert!(has("events {\n  |\n}", "worker_connections"));
    assert!(has("li|", "listen"));
    assert_eq!(offered("gzip |;"), ["on", "off"]);
    assert_eq!(
        offered("upstream app { server a; }\nserver { location / { proxy_pass http://a|; } }"),
        ["app"]
    );
    assert_eq!(offered("set $mine 1;\nreturn 200 $m|;")[0], "mine");
    assert_eq!(offered("location @old { }\ntry_files $uri @|;"), ["@old"]);
    assert_eq!(offered("log_format main a;\naccess_log /a m|;"), ["main"]);
    for nothing in ["# li|", "root /a|;", "map $a $b { d| }", "server_name a|;"] {
        assert!(offered(nothing).is_empty(), "{nothing}");
    }
}

#[test]
fn leads_to_declarations() {
    let text = "upstream app { server a; }\nmap $uri $kind { default 0; }\nserver { location / { proxy_pass http://app/x; } return 200 $kind$host; }";
    let at = |part: &str| text.rfind(part).expect("a use") + 1;
    assert_eq!(
        definition(text, at("app/x")).map(|s| s.of(text)),
        Some("app")
    );
    assert_eq!(definition(text, at("app/x")), Some(Span::new(9, 12)));
    assert_eq!(references(text, at("$kind")).len(), 2);
    assert_eq!(definition(text, at("$host")), None);
    let (shown, _) = hover(text, at("app/x")).expect("a hover");
    assert_eq!(shown, "```nginx\nupstream app { server a; }\n```");
}
