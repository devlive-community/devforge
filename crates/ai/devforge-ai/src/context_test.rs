use super::{ContextItem, Origin, Priority, budget, estimate_tokens, render};

fn item(kind: &str, priority: Priority, weight: f32, text: &str) -> ContextItem {
    ContextItem {
        kind: kind.into(),
        title: kind.into(),
        text: text.into(),
        origin: None,
        priority,
        weight,
        truncated: false,
    }
}

#[test]
fn tokens_are_estimated_by_width() {
    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcde"), 2);
    assert_eq!(estimate_tokens("你好"), 2);
}

#[test]
fn the_budget_keeps_what_matters_most() {
    let big = "line of code here\n".repeat(400); // ~1800 tokens
    let items = vec![
        item("recent", Priority::Recent, 1.0, "r"),
        item("related-low", Priority::Related, 0.2, &big),
        item("related-high", Priority::Related, 0.9, "x"),
        item("mentioned", Priority::Mentioned, 1.0, &big),
        item("focus", Priority::Focus, 1.0, "sel"),
    ];
    let kept = budget(items, 1200);
    let kinds: Vec<&str> = kept.items.iter().map(|i| i.kind.as_str()).collect();
    assert_eq!(kinds[0], "mentioned");
    assert!(kept.items[0].truncated, "cut to fit, at a line");
    assert!(kept.items[0].text.ends_with('\n'));
    assert!(kept.tokens <= 1200);
    let dropped: Vec<&str> = kept.dropped.iter().map(|d| d.kind.as_str()).collect();
    assert!(
        dropped.contains(&"related-low"),
        "related pieces are never cut: {dropped:?}"
    );

    let roomy = budget(
        vec![
            item("a", Priority::Recent, 1.0, "a"),
            item("b", Priority::Focus, 1.0, "b"),
        ],
        10_000,
    );
    assert_eq!(
        roomy
            .items
            .iter()
            .map(|i| i.kind.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert!(roomy.dropped.is_empty());
}

#[test]
fn pieces_render_with_their_origin() {
    let mut piece = item("file", Priority::Mentioned, 1.0, "fn a() {}");
    piece.title = "a.rs <main>".into();
    piece.origin = Some(Origin {
        path: "src/a.rs".into(),
        lines: Some((3, 9)),
    });
    assert_eq!(
        piece.origin.as_ref().map(Origin::label).as_deref(),
        Some("src/a.rs:3-9")
    );
    assert_eq!(
        render(&[piece]),
        "<context kind=\"file\" title=\"a.rs &lt;main>\" path=\"src/a.rs\" lines=\"3-9\">\nfn a() {}\n</context>\n"
    );
}
