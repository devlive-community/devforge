use super::*;

fn found(text: &str) -> Vec<(&'static str, String)> {
    analyze(text)
        .diagnostics
        .iter()
        .map(|d| (d.key, text[d.start..d.end].to_string()))
        .collect()
}

#[test]
fn colors_and_outlines() {
    let text = "http {\n  gzip on;\n  server {\n    listen 80;\n    server_name a.b;\n    location / { return 200 \"hi $host\"; }\n  }\n}\n";
    let structure = analyze(text);
    assert_eq!(found(text), []);
    let styled = |style: &str| -> Vec<&str> {
        let spans = structure.highlights.iter().filter(|h| h.style == style);
        spans
            .flat_map(|h| h.spans.chunks(2))
            .map(|s| &text[s[0]..s[1]])
            .collect()
    };
    assert_eq!(styled("constant"), ["$host"]);
    assert_eq!(styled("number"), ["80", "200"]);
    assert_eq!(styled("string"), ["\"hi ", "\""]);
    assert!(styled("keyword").contains(&"on"));
    let server = &structure.outline[0].children[0];
    assert_eq!(server.detail.as_deref(), Some("a.b"));
    assert_eq!(server.children[0].detail.as_deref(), Some("/"));
    assert_eq!(structure.folds.len(), 2);
}

#[test]
fn finds_mistakes() {
    for (text, expected) in [
        ("http { listen 80; }", Some(("nginx.wrong-place", "listen"))),
        (
            "server { proxy_pas http://a; }",
            Some(("nginx.meant", "proxy_pas")),
        ),
        ("server { lisetn 80; }", Some(("nginx.meant", "lisetn"))),
        ("server { more_set_headers a; }", None),
        // An included file: this may be right.
        ("listen 80;", None),
        ("stream { server { listen 80; proxy_pass a; } }", None),
        ("map $a $b { gzp 1; }", None),
        ("upstream a { server b:1; keepalive 2; }", None),
    ] {
        let expected: Vec<_> = expected
            .iter()
            .map(|(k, at)| (*k, at.to_string()))
            .collect();
        assert_eq!(found(text), expected, "{text}");
    }
}

#[test]
fn any_text_is_read() {
    let text =
        "http { map $a $b { x \"${y\"; } # é\n server é { return '$é'; a_by_lua_block { {} } } } }";
    for (start, _) in text.char_indices() {
        for (end, _) in text.char_indices().filter(|(end, _)| *end >= start) {
            analyze(&text[start..end]);
        }
    }
}
