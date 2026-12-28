use super::*;

#[test]
fn headings_after_it_are_listed_by_level() {
    let text = "# Doc\n\n## Before\n\n<!-- toc -->\nold\n<!-- tocstop -->\n\n## One\n\n### `deep` [link](x.md)\n\n## One\n";
    let at = place(text).expect("place");
    assert_eq!(
        table(text, &at),
        "<!-- toc -->\n\n- [One](#one)\n  - [`deep` link](#deep-link)\n- [One](#one-1)\n\n<!-- tocstop -->"
    );
}

#[test]
fn one_shown_as_code_is_none() {
    assert_eq!(place("```\n<!-- toc -->\n<!-- tocstop -->\n```\n"), None);
    assert_eq!(place("<!-- toc -->\n"), None);
}
