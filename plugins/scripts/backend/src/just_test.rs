use super::*;

#[test]
fn recipes_are_read_with_their_parameters() {
    let text = "\
set shell := ['bash', '-c']
version := '1.0'
alias b := build
export PORT := \"80\"

# Builds the thing
build mode='debug: fast' *flags: _prepare
    cargo build {{flags}}

[doc('Ships it')]
@release version +files:
    echo {{version}}

[private]
hidden:
_prepare:
    echo: no
test: (build 'a b')
";
    let found = recipes(text);
    let names: Vec<(&str, usize, bool)> = found
        .iter()
        .map(|entry| (entry.name.as_str(), entry.line, entry.listed))
        .collect();
    assert_eq!(
        names,
        [
            ("build", 6, true),
            ("release", 10, true),
            ("hidden", 14, false),
            ("_prepare", 15, false),
            ("test", 17, true),
        ]
    );
    assert_eq!(found[0].about.as_deref(), Some("Builds the thing"));
    assert_eq!(found[1].about.as_deref(), Some("Ships it"));
    let parameters = |entry: &Entry| -> Vec<(String, bool)> {
        let all = entry.parameters.iter();
        all.map(|p| (p.name.clone(), p.required)).collect()
    };
    assert_eq!(
        parameters(&found[0]),
        [("mode".to_string(), false), ("flags".into(), false)]
    );
    assert_eq!(
        parameters(&found[1]),
        [("version".to_string(), true), ("files".into(), true)]
    );
}
