use super::*;

/// The labels offered at the `|` of `text`.
fn offered(text: &str) -> Vec<String> {
    let offset = text.find('|').expect("a cursor");
    let programs = |start: &str| {
        ["git", "grep", "echo"]
            .iter()
            .filter(|name| name.starts_with(start))
            .map(ToString::to_string)
            .collect()
    };
    complete(&text.replacen('|', "", 1), offset, &programs)
        .iter()
        .map(|item| item["label"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[test]
fn completes_commands_and_variables() {
    let commands = offered("greet() { :; }\nname=1\ng|\n");
    assert_eq!(commands[0], "greet");
    assert!(commands.contains(&"git".to_string()));
    assert_eq!(commands.iter().filter(|name| *name == "echo").count(), 1);
    let variables = offered("name=1\necho \"$n|\"");
    assert_eq!(variables[0], "name");
    assert!(variables.contains(&"HOME".to_string()));
    assert!(!variables.contains(&"git".to_string()));
    assert_eq!(offered("name=1\necho ${|")[0], "name");
    for nothing in ["echo a|", "# g|", "./g|", "echo 'g|'"] {
        assert!(offered(nothing).is_empty(), "{nothing}");
    }
    let items = complete("ab=1\necho ${a", 13, &|_| Vec::new());
    assert_eq!(items[0]["insert"], "ab}");
}

#[test]
fn leads_to_declarations() {
    let text = "a=1\na=2\nf() { echo $a; }\nf\n";
    let used = text.find("$a").expect("a use") + 1;
    assert_eq!(definition(text, used), Some(Span::new(4, 5)));
    assert_eq!(references(text, used).len(), 3);
    let call = text.rfind('f').expect("a call");
    assert_eq!(definition(text, call), Some(Span::new(8, 9)));
    // A command the script does not declare.
    assert_eq!(definition("git status", 1), None);
    assert!(references("echo $HOME", 7).is_empty());
}

#[test]
fn hovers_with_the_comment() {
    let text = "#!/bin/sh\n# Says hi.\n#  twice\nf() {\n  :\n}\nf\n";
    let (shown, _) = hover(text, text.len() - 2).expect("a hover");
    assert_eq!(
        shown,
        "```shell\nf() {\n```\n\n```text\nSays hi.\n twice\n```"
    );
}
