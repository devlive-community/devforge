use super::*;

fn names(text: &str) -> Vec<(usize, String)> {
    headings(text)
        .into_iter()
        .map(|h| (h.level, h.name))
        .collect()
}

fn targets(text: &str) -> Vec<&str> {
    links(text).into_iter().map(|span| &text[span]).collect()
}

#[test]
fn headings_have_the_names_links_use() {
    let text = "---\ntitle: x\n---\n# Getting Started!\n\n## `run` it ##\n\n## [Set up](a.md) now\n\nTitle\n=====\n\nSub\n---\n\n## Same\n## Same\n## 安装 说明\n## Own {#mine}\n#no heading\n";
    let expected = [
        (1, "getting-started"),
        (2, "run-it"),
        (2, "set-up-now"),
        (1, "title"),
        (2, "sub"),
        (2, "same"),
        (2, "same-1"),
        (2, "安装-说明"),
        (2, "mine"),
    ];
    assert_eq!(names(text), expected.map(|(l, n)| (l, n.to_string())));
}

#[test]
fn a_rule_and_a_table_are_no_headings() {
    assert!(names("text\n\n---\n\n- item\n---\n\n| a |\n---\n").is_empty());
}

#[test]
fn code_has_no_headings_and_no_links() {
    let text = "```md\n# no\n[a](no.md)\n```\n~~~\n```\n# no\n~~~\n\n    # no\n    [a](no.md)\n\n<!--\n[a](no.md)\n-->\n`[a](no.md)` ``a ` [b](no.md)`` [c](yes.md)\n\n- item\n\n    [d](deep.md)\n";
    assert!(names(text).is_empty());
    assert_eq!(targets(text), ["yes.md", "deep.md"]);
}

#[test]
fn targets_are_found_in_every_form() {
    let text = "[a](one.md) ![b](two.png \"T\") [c](<with space.md>) [d](x_(y).md)\n[ref]: ./three.md 'T'\n[^1]: a note.md\n\\[no\\](text) [e]()\n[![f](pic.svg)](four.md#part)\n";
    assert_eq!(
        targets(text),
        [
            "one.md",
            "two.png",
            "with space.md",
            "x_(y).md",
            "./three.md",
            "pic.svg",
            "four.md#part"
        ]
    );
}

#[test]
fn ids_of_tags_are_names_too() {
    assert_eq!(ids("<a id=\"x\"></a> <a name='y'>"), ["x", "y"]);
}
