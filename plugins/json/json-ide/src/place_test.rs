use super::*;

/// The place at the `|` of `text`: its path, the keys beside a key, and what follows.
fn place(text: &str) -> String {
    let offset = text.find('|').expect("a mark");
    let Some(place) = at(&text.replacen('|', "", 1), offset) else {
        return "none".into();
    };
    let path: String = place
        .path
        .iter()
        .map(|step| match step {
            Step::Key(name) => format!("/{name}"),
            Step::Item(index) => format!("/{index}"),
        })
        .collect();
    let what = match place.beside {
        Some(keys) => format!("key {path} {keys:?}"),
        None => format!("value {path}"),
    };
    let followed = if place.followed { " followed" } else { "" };
    let comma = if place.comma { " comma" } else { "" };
    format!("{what}{followed}{comma}")
}

#[test]
fn a_key_goes_where_an_entry_may_begin() {
    assert_eq!(place("{|}"), "key  []");
    assert_eq!(place("{ \"a\": 1, | }"), "key  [\"a\"]");
    assert_eq!(place("{ | \"a\": 1 }"), "key  [\"a\"] comma");
    assert_eq!(place("{ \"a\": { \"na|\" } }"), "key /a []");
    assert_eq!(place("{ \"a\": { \"na|\n } }"), "key /a []");
    assert_eq!(place("{ \"n|a\": 1, \"b\": 2 }"), "key  [\"b\"] followed");
}

#[test]
fn a_value_goes_after_a_colon_and_into_an_array() {
    assert_eq!(place("{ \"a\": | }"), "value /a");
    assert_eq!(place("{ \"a\": \"x|\", \"b\": 1 }"), "value /a");
    assert_eq!(place("{ \"a\": tr|\n \"b\": 1 }"), "value /a comma");
    assert_eq!(place("{ \"a\": [1, |] }"), "value /a/1");
    assert_eq!(place("|"), "value ");
}

#[test]
fn nothing_goes_into_comments_and_after_a_value() {
    assert_eq!(place("{ // a|\n }"), "none");
    assert_eq!(place("{ /* | */ }"), "none");
    assert_eq!(place("{ \"a\": 1 | }"), "none");
}

#[test]
fn a_reference_leads_to_what_it_names() {
    let text = r##"{ "defs": { "a/b": { "type": "string" } }, "x": { "$ref": "#/defs/a~1b" } }"##;
    let offset = text.find("#/defs").expect("reference");
    let found = reference(text, offset).expect("found");
    assert_eq!(&text[found.start..found.end], "\"a/b\"");
    assert_eq!(reference(text, 3), None);
}
