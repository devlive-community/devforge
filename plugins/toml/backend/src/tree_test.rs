use serde_json::json;

use super::build;
use crate::parse::parse;

fn read(text: &str) -> (serde_json::Value, Vec<String>) {
    let mut document = parse(text);
    let value = build(&mut document).to_value();
    let problems = document.problems.iter();
    let problems = problems.map(|p| format!("{} {}", p.key, p.name.as_deref().unwrap_or_default()));
    (value, problems.collect())
}

#[test]
fn tables_and_dotted_keys_make_one_value() {
    let text = "top = 1\n[a.b]\nx.y = 1\nx.z = 'q'\n[a]\nk = [1, {m = true}]\n[[list]]\nn = 1\n[list.sub]\ns = 2\n[[list]]\nn = 3\n";
    let wanted = json!({
        "top": 1,
        "a": { "b": { "x": { "y": 1, "z": "q" } }, "k": [1, { "m": true }] },
        "list": [{ "n": 1, "sub": { "s": 2 } }, { "n": 3 }],
    });
    assert_eq!(read(text), (wanted, vec![]));
}

#[test]
fn what_is_given_twice_is_told() {
    for (text, wanted) in [
        ("a = 1\na = 2\n", "toml.duplicate-key a"),
        ("a = 1\na.b = 2\n", "toml.duplicate-key a.b"),
        ("[a]\n[a]\n", "toml.duplicate-table a"),
        ("a = {}\n[a.b]\n", "toml.duplicate-table a.b"),
        ("[a]\n[[a]]\n", "toml.duplicate-table a"),
        ("x = {b = 1, b = 2}\n", "toml.duplicate-key b"),
    ] {
        assert_eq!(read(text).1, [wanted], "{text}");
    }
    assert_eq!(read("[a.b]\n[a]\nc = 1\n").1, Vec::<String>::new());
}
