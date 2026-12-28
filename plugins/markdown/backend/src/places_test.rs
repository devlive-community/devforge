use super::*;

fn folder() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    fs::create_dir_all(root.join("docs/img")).expect("folders");
    for (name, text) in [
        ("README.md", ""),
        ("docs/guide.md", "# Guide\n\n## Set Up\n"),
        ("docs/a b.md", ""),
        ("docs/img/x.png", ""),
    ] {
        fs::write(root.join(name), text).expect("write");
    }
    temp
}

fn said(root: &Path, text: &str) -> Vec<(&'static str, String)> {
    let found = broken(&root.join("README.md"), text);
    found.into_iter().map(|b| (b.key, b.about)).collect()
}

#[test]
fn links_that_lead_somewhere_are_fine() {
    let temp = folder();
    let text = "# Top\n[a](docs/guide.md#set-up) [b](#top) [c](docs/a%20b.md) ![d](docs/img/x.png) [e](https://x.org/no) [f](mailto:a@b.c) [g](docs/guide) [h](docs/guide.html) [i](/docs/guide.md) [j](/nowhere) [k](docs) [l]({{ page }}) [m](//x.org/y) [n](docs/../docs/guide.md?x=1)\n";
    assert_eq!(said(temp.path(), text), []);
}

#[test]
fn links_that_lead_nowhere_say_why() {
    let temp = folder();
    let text = "# Top\n[a](docs/gone.md) ![b](docs/no%20pic.png) [c](#bottom) [d](docs/guide.md#set-down)\n";
    let expected = [
        ("finding.file", "docs/gone.md"),
        ("finding.file", "docs/no pic.png"),
        ("finding.heading", "bottom"),
        ("finding.heading", "set-down"),
    ];
    assert_eq!(
        said(temp.path(), text),
        expected.map(|(k, a)| (k, a.to_string()))
    );
}

fn offered(root: &Path, text: &str) -> Vec<String> {
    let offset = text.find('|').expect("cursor");
    let text = text.replace('|', "");
    let items = complete(&root.join("README.md"), &text, offset);
    items
        .iter()
        .map(|item| {
            let at = |key: &str| item[key].as_u64().and_then(|n| usize::try_from(n).ok());
            let (start, end) = (at("start").expect("start"), at("end").expect("end"));
            format!(
                "{}{}",
                &text[..start],
                item["insert"].as_str().unwrap_or("")
            ) + &text[end..]
        })
        .collect()
}

#[test]
fn a_link_being_written_is_offered_files_and_headings() {
    let temp = folder();
    let root = temp.path();
    assert_eq!(offered(root, "[a](|)"), ["[a](docs/)"]);
    assert_eq!(
        offered(root, "[a](docs/g|"),
        ["[a](docs/a%20b.md", "[a](docs/guide.md", "[a](docs/img/"]
    );
    assert_eq!(
        offered(root, "[a](docs/guide.md#s|)"),
        ["[a](docs/guide.md#guide)", "[a](docs/guide.md#set-up)"]
    );
    assert_eq!(
        offered(root, "# Top\n\n[ref]: #|"),
        ["# Top\n\n[ref]: #top"]
    );
    for nothing in [
        "a |",
        "[a](b.md) |",
        "`[a](|",
        "[a](https://|",
        "```\n[a](|\n```",
    ] {
        assert!(offered(root, nothing).is_empty(), "{nothing}");
    }
}
