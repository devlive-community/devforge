use super::{IndentStyle, LineEnding, PrintOptions, print};
use crate::{
    Doc, GroupId, align, blank_line, concat, group, group_with_id, hard_line, if_break,
    if_group_breaks, indent, line, line_suffix, literal, soft_line, text,
};

fn width(width: u32) -> PrintOptions {
    PrintOptions {
        width,
        ..PrintOptions::default()
    }
}

/// `name(a, b, …)` with its arguments on lines of their own when they do not fit.
fn call(name: &str, args: &[&str]) -> Doc {
    let mut parts = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            parts.extend([text(","), line()]);
        }
        parts.push(text(*arg));
    }
    group([
        text(format!("{name}(")),
        indent([soft_line(), concat(parts), if_break(text(","), "")]),
        soft_line(),
        text(")"),
    ])
}

#[test]
fn a_group_stays_flat_while_it_fits() {
    let doc = call("f", &["alpha", "beta"]);
    assert_eq!(print(&doc, &width(16)), "f(alpha, beta)");
    assert_eq!(print(&doc, &width(13)), "f(\n    alpha,\n    beta,\n)");
}

#[test]
fn inner_groups_decide_again_inside_a_broken_one() {
    let doc = group([
        text("outer("),
        indent([
            soft_line(),
            call("inner", &["a", "b"]),
            text(","),
            line(),
            text("last"),
        ]),
        soft_line(),
        text(")"),
    ]);
    assert_eq!(
        print(&doc, &width(20)),
        "outer(\n    inner(a, b),\n    last\n)"
    );
}

#[test]
fn what_follows_a_group_counts_up_to_the_next_line_break() {
    // The group fits alone, not with the text after it on the same line.
    let doc = concat([call("f", &["a", "b"]), text(" + something")]);
    assert_eq!(print(&doc, &width(20)), "f(a, b) + something");
    assert_eq!(print(&doc, &width(12)), "f(\n    a,\n    b,\n) + something");
}

#[test]
fn hard_lines_break_their_groups_and_blank_lines_keep_an_empty_line() {
    let doc = group([
        text("{"),
        indent([hard_line(), text("a;"), blank_line(), text("b;")]),
        hard_line(),
        text("}"),
    ]);
    assert_eq!(print(&doc, &width(80)), "{\n    a;\n\n    b;\n}");
}

#[test]
fn broken_lines_lose_their_trailing_spaces() {
    let doc = concat([
        text("a"),
        text("  "),
        hard_line(),
        indent([hard_line(), text("b")]),
    ]);
    assert_eq!(print(&doc, &width(80)), "a\n\n    b");
}

#[test]
fn tabs_and_alignment_indent_as_asked() {
    let doc = concat([
        text("x"),
        indent([hard_line(), text("y"), align(2, [hard_line(), text("z")])]),
    ]);
    let tabs = PrintOptions {
        indent: IndentStyle::Tabs(4),
        ..width(80)
    };
    assert_eq!(print(&doc, &tabs), "x\n\ty\n\t  z");
    let crlf = PrintOptions {
        line_ending: LineEnding::CrLf,
        ..width(80)
    };
    assert_eq!(print(&doc, &crlf), "x\r\n    y\r\n      z");
}

#[test]
fn a_tab_counts_as_its_width_when_measuring() {
    let doc = indent([hard_line(), call("f", &["aa", "bb"])]);
    let tabs = |columns| PrintOptions {
        indent: IndentStyle::Tabs(columns),
        ..width(14)
    };
    assert_eq!(print(&doc, &tabs(2)), "\n\tf(aa, bb)");
    assert_eq!(print(&doc, &tabs(8)), "\n\tf(\n\t\taa,\n\t\tbb,\n\t)");
}

#[test]
fn literals_keep_their_lines_and_break_the_groups_around() {
    let doc = group([
        text("a"),
        indent([line(), literal("/* one\n   two */"), line(), text("b")]),
    ]);
    assert_eq!(print(&doc, &width(80)), "a\n    /* one\n   two */\n    b");
}

#[test]
fn trailing_comments_wait_for_the_line_break() {
    let doc = concat([
        text("a;"),
        line_suffix(text(" // note")),
        text(" b;"),
        hard_line(),
        text("c;"),
        line_suffix(text(" // end")),
    ]);
    assert_eq!(print(&doc, &width(80)), "a; b; // note\nc; // end");
}

#[test]
fn a_named_group_steers_content_after_it() {
    let id = GroupId(7);
    let doc = concat([
        group_with_id(
            id,
            [
                text("("),
                indent([soft_line(), text("long_argument")]),
                soft_line(),
                text(")"),
            ],
        ),
        if_group_breaks(id, text(" {broken}"), text(" {flat}")),
    ]);
    assert_eq!(print(&doc, &width(40)), "(long_argument) {flat}");
    assert_eq!(print(&doc, &width(10)), "(\n    long_argument\n) {broken}");
}

#[test]
fn deep_documents_need_no_deep_stack_and_cost_what_their_text_does() {
    let n = 100_000;
    // Groups in groups that all fit, and indentation in indentation with one line break.
    let mut flat = text("x");
    let mut deep = concat([hard_line(), text("y")]);
    for _ in 0..n {
        flat = group([text("("), flat, text(")")]);
        deep = indent(deep);
    }
    let started = std::time::Instant::now();
    let printed = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let wide = PrintOptions {
                width: u32::MAX / 2,
                ..PrintOptions::default()
            };
            (print(&flat, &wide), print(&deep, &width(80)))
        })
        .expect("thread")
        .join()
        .expect("prints");
    assert_eq!(printed.0.len(), 2 * n + 1);
    assert_eq!(printed.1.len(), 4 * n + 2);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
