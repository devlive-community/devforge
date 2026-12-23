use super::{complete, definition, hover, references};

/// The text without its `|`, and where that was.
fn at(marked: &str) -> (String, usize) {
    let offset = marked.find('|').expect("a cursor");
    (marked.replacen('|', "", 1), offset)
}

fn offered(marked: &str) -> Vec<String> {
    let (text, offset) = at(marked);
    complete(&text, offset)
        .iter()
        .map(|item| {
            let range = [&item["start"], &item["end"]].map(|n| n.as_u64().expect("offset"));
            let [start, end] = range.map(|n| usize::try_from(n).expect("offset"));
            let insert = item["insert"].as_str().expect("insert");
            format!("{}{insert}{}", &text[..start], &text[end..])
        })
        .map(|text| text.lines().last().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn instructions_are_offered_where_one_starts() {
    for marked in ["|", "FROM a\n|", "FROM a\nfr|", "FROM a\n\n  |"] {
        assert!(offered(marked).len() > 10, "{marked}");
    }
    assert_eq!(offered("FROM a\nW|")[3], "WORKDIR ");
    assert!(offered("ONBUILD R|").contains(&"ONBUILD RUN ".to_string()));
    assert!(offered("# a|").is_empty());
    assert!(offered("FROM a\nWORKDIR |").is_empty());
}

#[test]
fn stages_options_and_variables_are_offered_where_they_go() {
    let start = "ARG V=1\nFROM a AS one\nFROM b\nARG W\n";
    let after = |line: &str| offered(&format!("{start}{line}"));
    assert_eq!(after("COPY --from=|"), ["COPY --from=one"]);
    assert_eq!(after("COPY --fr|")[0], "COPY --from=");
    assert_eq!(after("RUN echo $|"), ["RUN echo $W"]);
    assert_eq!(after("RUN echo ${|"), ["RUN echo ${W}"]);
    assert_eq!(after("FROM |"), ["FROM one"]);
    assert_eq!(after("FROM x:$|"), ["FROM x:$V"]);
    assert_eq!(after("FROM x |"), ["FROM x AS "]);
    assert!(after("RUN ls -|").is_empty());
}

#[test]
fn names_lead_to_where_they_are_declared() {
    let there = |marked: &str| {
        let (text, offset) = at(marked);
        definition(&text, offset).map(|span| (span.start, span.of(&text).to_string()))
    };
    let stage = there("FROM a AS one\nFROM b\nCOPY --from=o|ne x y\n");
    assert_eq!(stage, Some((10, "one".into())));
    // An ARG without a value brings in the one before the stages.
    let global = there("ARG V=1\nFROM a\nARG V\nRUN echo ${V|}\n");
    assert_eq!(global, Some((4, "V".into())));
    let own = there("ARG V=1\nFROM a\nARG V=2\nRUN echo $|V\n");
    assert_eq!(own, Some((19, "V".into())));
    // Another stage does not see it.
    assert_eq!(there("FROM a\nENV V 1\nFROM b\nRUN echo $V|\n"), None);
}

#[test]
fn every_use_is_found() {
    let (text, offset) = at("ARG V|=1\nFROM a:$V\nARG V\nRUN $V \"${V:-x}\" \\$V\n");
    assert_eq!(references(&text, offset).len(), 5);
}

#[test]
fn hovering_shows_the_form_or_the_declaration() {
    let shown = |marked: &str| {
        let (text, offset) = at(marked);
        hover(&text, offset).map(|(markdown, _)| markdown)
    };
    assert!(shown("EXPO|SE 80").expect("form").contains("<port>"));
    let declared = shown("FROM a\nENV V=1\nRUN $|V\n").expect("declaration");
    assert_eq!(declared, "```dockerfile\nENV V=1\n```");
    assert_eq!(shown("FROM a|"), None);
}
