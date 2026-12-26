use super::*;

fn keys(text: &str) -> Vec<(&'static str, String)> {
    analyze(text)
        .diagnostics
        .iter()
        .map(|d| (d.key, text[d.start..d.end].to_string()))
        .collect()
}

#[test]
fn reads_what_env_files_hold() {
    let text = "# note\nA=1 # one\nexport B = \"x $A\ny\" # two\nC='$A'\nD=a#b${A}\nE=\n\nF=https://x/?a=b&c\n";
    assert_eq!(keys(text), []);
    let env = read(text);
    let values: Vec<_> = env.entries.iter().map(|e| e.value.of(text)).collect();
    assert_eq!(
        values,
        [
            "1",
            "\"x $A\ny\"",
            "'$A'",
            "a#b${A}",
            "",
            "https://x/?a=b&c"
        ]
    );
    let uses: Vec<_> = env.entries.iter().map(|e| e.uses.len()).collect();
    assert_eq!(uses, [0, 1, 0, 1, 0, 0]);
    let comments: Vec<_> = env.comments.iter().map(|c| c.of(text)).collect();
    assert_eq!(comments, ["# note", "# one", "# two"]);
    let outline = analyze(text).outline;
    assert!(outline.iter().all(|node| node.detail.is_none()));
    assert_eq!(outline[1].name, "B");
}

#[test]
fn marks_mistakes() {
    assert_eq!(
        keys("A=1\nA=2\nhello\na b=1\nB=\"x\n"),
        [
            ("dotenv.duplicate", "A".into()),
            ("dotenv.no-value", "hello".into()),
            ("dotenv.no-value", "a b=1".into()),
            ("shell.open-quote", "\"".into()),
        ]
    );
}

#[test]
fn leads_and_completes() {
    let text = "HOST=a\nURL=http://${HOST}/$H\n";
    let used = text.find("${HOST").expect("a use") + 3;
    assert_eq!(definition(text, used), Some(Span::new(0, 4)));
    assert_eq!(references(text, 1).len(), 2);
    let items = complete(text, text.len() - 1, &[]);
    assert_eq!(items[0]["insert"], "HOST");
    assert!(complete(text, 5, &[]).is_empty());
}

#[test]
fn files_beside_know_more_names() {
    let others = [Beside {
        path: ".env.example".into(),
        text: "HOST=\nPORT=$HOST\n".into(),
    }];
    let inserts = |text: &str| -> Vec<String> {
        let offset = text.find('|').expect("a mark");
        let items = complete(&text.replacen('|', "", 1), offset, &others);
        let insert = |item: &serde_json::Value| item["insert"].as_str().map(str::to_string);
        items.iter().filter_map(insert).collect()
    };
    assert_eq!(inserts("HOST=a\n|"), ["PORT="]);
    assert_eq!(inserts("export P|=1"), ["HOST", "PORT"]);
    assert_eq!(inserts("A=${P|"), ["A}", "HOST}", "PORT}"]);
    assert!(inserts("A=b|").is_empty() && inserts("# |").is_empty());
    let text = "A=$PORT\nHOST=1\n";
    let places = |offset, used| elsewhere(text, offset, &others, used).len();
    assert_eq!(
        (places(4, false), places(9, false), places(9, true)),
        (1, 1, 2)
    );
    assert_eq!(definition(text, 4), None);
}

#[test]
fn any_text_is_read() {
    let text = "export A=\"é$\\\"${B\"\n#x\nC='\n${é}$";
    for (start, _) in text.char_indices() {
        for (end, _) in text.char_indices().filter(|(end, _)| *end >= start) {
            analyze(&text[start..end]);
            complete(&text[start..end], end - start, &[]);
        }
    }
}
