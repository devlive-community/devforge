use super::*;

fn ask(method: &str, name: &str, text: &str) -> (Value, String) {
    let offset = text.find('|').expect("a place");
    let text = text.replacen('|', "", 1);
    let args = json!({ "path": format!("/p/{name}"), "text": text, "offset": offset });
    (answer(method, args).expect("answer"), text)
}

/// What the text becomes when `label` is chosen at the `|`.
fn chosen(name: &str, text: &str, label: &str) -> String {
    let (answer, text) = ask("completion", name, text);
    let items = answer["items"].as_array().expect("items");
    let item = items.iter().find(|item| item["label"] == label);
    let item = item.unwrap_or_else(|| panic!("no {label} in {} items", items.len()));
    let at = |key: &str| usize::try_from(item[key].as_u64().expect("place")).expect("usize");
    let insert = item["insert"].as_str().expect("insert");
    format!("{}{insert}{}", &text[..at("start")], &text[at("end")..])
}

fn labels(name: &str, text: &str) -> Vec<String> {
    let (answer, _) = ask("completion", name, text);
    let items = answer["items"].as_array().expect("items");
    items
        .iter()
        .map(|i| i["label"].as_str().expect("label").to_string())
        .collect()
}

#[test]
fn the_words_are_there() {
    assert!(WORDS.properties.len() > 500);
    assert!(WORDS.rules.iter().any(|rule| rule.name == "@media"));
}

#[test]
fn properties_and_their_values_complete() {
    assert_eq!(chosen("a.css", "a { disp| }", "display"), "a { display:  }");
    assert_eq!(
        chosen("a.css", "a { disp|: flex }", "display"),
        "a { display: flex }"
    );
    assert_eq!(
        chosen("a.css", "a { display: fl| }", "flex"),
        "a { display: flex }"
    );
    assert_eq!(
        chosen("a.css", "a { display:| }", "flex"),
        "a { display:flex }"
    );
    assert_eq!(
        chosen("a.css", "a { color: r|", "rebeccapurple"),
        "a { color: rebeccapurple"
    );
    assert!(!labels("a.css", "a { display: | }").contains(&"red".to_string()));
    let all = labels("a.css", "a { display: | }");
    let unique: std::collections::BTreeSet<_> = all.iter().collect();
    assert_eq!(unique.len(), all.len(), "nothing twice");
}

#[test]
fn rules_pseudo_classes_and_variables_complete() {
    assert_eq!(chosen("a.css", "@me|", "@media"), "@media ");
    assert_eq!(chosen("a.css", "a:ho| {}", ":hover"), "a:hover {}");
    assert_eq!(chosen("a.scss", "p { a:ho| }", ":hover"), "p { a:hover }");
    assert_eq!(chosen("a.scss", "p { &:ho| }", ":hover"), "p { &:hover }");
    assert_eq!(
        chosen("a.css", ":root { --gap: 1px } a { top: | }", "--gap"),
        ":root { --gap: 1px } a { top: var(--gap) }"
    );
    assert_eq!(
        chosen("a.css", ":root { --gap: 1px } a { top: var(--|) }", "--gap"),
        ":root { --gap: 1px } a { top: var(--gap) }"
    );
    assert_eq!(
        chosen("a.scss", "$gap: 1px; a { top: $| }", "$gap"),
        "$gap: 1px; a { top: $gap }"
    );
    assert_eq!(
        chosen("a.less", "@gap: 1px; a { top: @| }", "@gap"),
        "@gap: 1px; a { top: @gap }"
    );
}

#[test]
fn pages_complete_in_their_style_elements_only() {
    assert_eq!(
        chosen("a.vue", "<p>x</p><style>a { disp| }</style>", "display"),
        "<p>x</p><style>a { display:  }</style>"
    );
    assert!(labels("a.vue", "<script>const a = { disp| }</script>").is_empty());
}

#[test]
fn words_are_described() {
    let (hover, text) = ask("hover", "a.css", "a { disp|lay: flex }");
    assert!(
        hover["markdown"]
            .as_str()
            .expect("text")
            .contains("display")
    );
    assert_eq!(hover["start"], text.find("display").expect("place"));
    let (hover, _) = ask("hover", "a.css", "a { display: fl|ex }");
    assert!(
        hover["markdown"]
            .as_str()
            .expect("text")
            .contains("flex container")
    );
    assert_ne!(ask("hover", "a.css", "a:ho|ver {}").0, Value::Null);
    assert_eq!(ask("hover", "a.css", "a|bc {}").0, Value::Null);
}
