use super::*;

const TEXT: &str = "# Doc\n\ntext\n\n## One\n\n|a|b|\n|-|-|\n|long|1|\n\n## Two\n";

fn after(text: &str, at: &str) -> Vec<(&'static str, String)> {
    let offset = text.find(at).expect("place");
    fixes(text, offset)
        .into_iter()
        .map(|(key, span, new)| {
            let mut text = text.to_string();
            text.replace_range(span, &new);
            (key, text)
        })
        .collect()
}

#[test]
fn a_document_is_formatted_once() {
    let formatted = format(TEXT);
    assert_eq!(
        formatted,
        TEXT.replace(
            "|a|b|\n|-|-|\n|long|1|",
            "| a    | b   |\n| ---- | --- |\n| long | 1   |"
        )
    );
    assert_eq!(format(&formatted), formatted);
}

#[test]
fn a_table_of_contents_is_put_in_and_kept_up() {
    let found = after(TEXT, "Doc");
    assert_eq!(found[0].0, "fix.tocInsert");
    let with = &found[0].1;
    assert!(with.starts_with(
        "# Doc\n\n<!-- toc -->\n\n- [One](#one)\n- [Two](#two)\n\n<!-- tocstop -->\n\ntext\n"
    ));
    // It is up to date, so there is nothing to offer.
    assert!(after(with, "[One]").is_empty());
    let renamed = with.replace("## Two", "## Three");
    assert_eq!(after(&renamed, "[One]")[0].0, "fix.tocUpdate");
    assert!(format(&renamed).contains("- [Three](#three)"));
}

#[test]
fn a_fix_is_offered_where_it_applies() {
    assert_eq!(after(TEXT, "long")[0].0, "fix.table");
    assert!(after(TEXT, "text").is_empty());
}

#[test]
fn findings_say_line_and_column() {
    let found = findings(Path::new("/nowhere/a.md"), "ü [x](gone.md)\n");
    assert_eq!(
        (&found[0]["line"], &found[0]["column"]),
        (&json!(1), &json!(7))
    );
    assert_eq!(found[0]["params"], json!({ "path": "gone.md" }));
}
