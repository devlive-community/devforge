use super::{Injector, matches};
use crate::analyze_with;

fn json_in(pattern: Option<&str>) -> Vec<Injector> {
    vec![Injector {
        language: "json".into(),
        place: "value".into(),
        pattern: pattern.map(str::to_string),
    }]
}

/// The injected texts of `text`, each piece's text joined.
fn injected(text: &str, injectors: &[Injector]) -> Vec<String> {
    analyze_with(text, injectors)
        .injections
        .iter()
        .map(|i| i.pieces.iter().map(|p| &text[p.start..p.end]).collect())
        .collect()
}

#[test]
fn patterns_match_with_stars() {
    assert!(matches("*.json", "config.json"));
    assert!(!matches("*.json", "config.yaml"));
    assert!(matches("a*b*c", "a-b-c"));
    assert!(!matches("a*b*c", "a-c"));
    assert!(matches("run", "run"));
    assert!(!matches("run", "runs"));
    assert!(matches("*", ""));
}

#[test]
fn values_of_matching_keys_are_injected() {
    let text = "data:\n  a.json: |\n    {\"a\": [\n      1]}\n  b.json: '{\"b\": 2}'\n  c.json: \"[3]\"\n  d.json: [4]\n  e.yaml: x\n  f.json: {}\n";
    assert_eq!(
        injected(text, &json_in(Some("*.json"))),
        ["{\"a\": [\n  1]}", "{\"b\": 2}", "[3]"],
        "a flow sequence or mapping is YAML, not a scalar"
    );
}

#[test]
fn plain_scalars_and_unclosed_quotes_are_taken_as_written() {
    let text = "k: [1,\n  2]\n";
    let found = injected(text, &json_in(None));
    assert!(found.is_empty(), "a flow sequence is no scalar: {found:?}");
    let text = "k: 1 2\nq: '[1\n";
    assert_eq!(injected(text, &json_in(None)), ["1 2", "[1"]);
}

#[test]
fn other_places_and_no_injectors_inject_nothing() {
    let text = "a.json: '{}'\n";
    assert!(injected(text, &[]).is_empty());
    let other = vec![Injector {
        language: "json".into(),
        place: "comment".into(),
        pattern: None,
    }];
    assert!(injected(text, &other).is_empty());
}
