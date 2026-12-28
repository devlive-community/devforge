use serde_json::json;

use super::*;

struct Plain;

impl Writing for Plain {
    fn key(&self, name: &str) -> String {
        name.to_string()
    }

    fn value(&self, value: &Value) -> Option<String> {
        (!value.is_null()).then(|| value.to_string())
    }

    fn entry(&self, written: &str, about: &About) -> String {
        let blank = if only(about, "string") {
            "\"${1}\""
        } else {
            "${1}"
        };
        format!("{written} = {blank}")
    }
}

fn member(name: &str, required: bool, deprecated: bool) -> Member {
    Member {
        name: name.into(),
        required,
        about: About {
            types: vec!["string".into()],
            description: Some(format!("About {name}")),
            deprecated,
            ..About::default()
        },
    }
}

fn spot(here: &str) -> Spot<'_> {
    Spot {
        span: Span::new(3, 3 + here.len()),
        here,
        followed: false,
        after: ",",
    }
}

#[test]
fn needed_names_come_first_and_deprecated_ones_last() {
    let members = vec![
        member("old", true, true),
        member("a", false, false),
        member("n{}", true, false),
    ];
    let items = names(members, spot(""), &Plain);
    let labels: Vec<_> = items.iter().map(|item| &item["label"]).collect();
    assert_eq!(labels, ["n{}", "a", "old"]);
    assert_eq!(items[0]["insert"], "n\\{\\} = \"${1}\",");
    assert_eq!(items[1]["documentation"], "About a");
}

#[test]
fn a_name_begun_with_a_quote_stays_quoted_and_one_with_its_value_is_only_a_name() {
    let begun = names(vec![member("a", false, false)], spot("'a"), &Plain);
    assert_eq!(begun[0]["insert"], "\"a\" = \"${1}\",");
    assert_eq!(begun[0]["filter"], "'a'");
    let followed = Spot {
        followed: true,
        ..spot("x")
    };
    let renamed = names(vec![member("a", false, false)], followed, &Plain);
    assert_eq!(renamed[0]["insert"], "a");
    assert_eq!(renamed[0].get("snippet"), None);
}

#[test]
fn values_are_those_listed_the_booleans_and_the_default() {
    let labels = |about: &About| -> Vec<String> {
        let items = values(about, spot(""), &Plain);
        let label = |item: &Value| item["label"].as_str().unwrap_or_default().to_string();
        items.iter().map(label).collect()
    };
    let listed = About {
        values: vec![(json!("a"), None), (json!(null), None)],
        default: Some(json!("b")),
        ..About::default()
    };
    assert_eq!(labels(&listed), ["\"a\"", "\"b\""]);
    let flag = About {
        types: vec!["boolean".into()],
        default: Some(json!(true)),
        ..About::default()
    };
    assert_eq!(labels(&flag), ["true", "false"]);
}
