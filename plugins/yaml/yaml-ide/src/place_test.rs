use super::*;

/// The place at the `|` of `text`: `key <path> [<keys>]` and `value <path>`.
fn place(text: &str) -> String {
    let offset = text.find('|').expect("a mark");
    let text = text.replacen('|', "", 1);
    let show = |path: &[Step]| -> String {
        let steps = path.iter().map(|step| match step {
            Step::Key(name) => format!("/{name}"),
            Step::Item(index) => format!("/{index}"),
        });
        steps.collect()
    };
    let Some(place) = at(&text, offset) else {
        return "none".into();
    };
    let key = place
        .key
        .map(|(path, keys)| format!("key {} {keys:?}", show(&path)));
    let value = place.value.map(|path| format!("value {}", show(&path)));
    let parts: Vec<String> = key.into_iter().chain(value).collect();
    parts.join(", ")
}

#[test]
fn a_new_line_takes_a_key_of_the_mapping_its_column_is_in() {
    assert_eq!(place("|"), "key  [], value ");
    assert_eq!(place("name: x\n|"), "key  [\"name\"]");
    assert_eq!(place("name: x\nru|\non: push\n"), "key  [\"name\", \"on\"]");
    let nested = "jobs:\n  build:\n    steps: 1\n    |\n  test: 1\n";
    assert_eq!(place(nested), "key /jobs/build [\"steps\"]");
    assert_eq!(
        place("jobs:\n  build:\n    |\n"),
        "key /jobs/build [], value /jobs/build"
    );
    assert_eq!(
        place("jobs:\n  build:\n    ru|\nx: 1\n"),
        "key /jobs/build [], value /jobs/build"
    );
}

#[test]
fn items_take_a_key_or_a_value() {
    assert_eq!(place("on:\n  - pu|\n"), "key /on/0 [], value /on/0");
    assert_eq!(
        place("steps:\n  - name: a\n    |\n  - name: b\n"),
        "key /steps/0 [\"name\"]"
    );
    assert_eq!(place("on: [push, |]\n"), "key /on/1 [], value /on/1");
    assert_eq!(place("a: { b: 1, | }\n"), "key /a [\"b\"]");
}

#[test]
fn after_a_key_stands_its_value() {
    assert_eq!(place("shell: |\nrun: x\n"), "value /shell");
    assert_eq!(place("shell: ba|sh\n"), "value /shell");
    assert_eq!(place("shell: 'ba|'\n"), "value /shell");
    assert_eq!(place("sh|ell: x\n"), "key  []");
}

#[test]
fn comments_block_scalars_and_a_colon_without_its_space_take_nothing() {
    assert_eq!(place("# a |\n"), "none");
    assert_eq!(place("run: >\n  echo |\n"), "none");
    assert_eq!(place("run:|\n"), "none");
}

#[test]
fn an_alias_leads_to_the_last_anchor_before_it() {
    let text = "a: &x 1\nb: &x 2\nc: *x\nd: &x 3\n";
    let found = anchor(text, text.find("*x").expect("alias") + 1).expect("anchor");
    assert_eq!((found.start, &text[found.start..found.end]), (11, "&x"));
    assert_eq!(anchor(text, 0), None);
}
