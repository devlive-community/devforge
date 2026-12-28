use serde_json::{Value, json};

use super::*;

fn read(text: &str) -> Vec<Value> {
    let root = devforge_yaml_parser::parse(text).syntax();
    documents(&root).iter().map(Instance::to_value).collect()
}

#[test]
fn scalars_are_read_as_the_core_schema_says() {
    let text = "a: 1\nb: 0x1F\nc: -2.5e1\nd: true\ne: 'true'\nf: ~\ng:\nh: 2026-12-28\ni: yes\nj: !!str 5\nk: 0o17\n";
    assert_eq!(
        read(text),
        [json!({
            "a": 1, "b": 31, "c": -25, "d": true, "e": "true", "f": null, "g": null,
            "h": "2026-12-28", "i": "yes", "j": "5", "k": 15,
        })]
    );
}

#[test]
fn collections_nest_and_documents_stand_alone() {
    let text = "a:\n  - x\n  -\n  - b: [1, {c: 2}, d: 3]\n---\nz: |\n  one\n    two\n";
    assert_eq!(
        read(text),
        [
            json!({ "a": ["x", null, { "b": [1, { "c": 2 }, { "d": 3 }] }] }),
            json!({ "z": "one\n  two\n" }),
        ]
    );
}

#[test]
fn aliases_and_merged_keys_stand_for_what_they_name() {
    let text = "base: &b\n  image: x\n  user: a\nweb:\n  <<: *b\n  user: b\nlist: [*b]\n";
    let base = json!({ "image": "x", "user": "a" });
    assert_eq!(
        read(text),
        [json!({ "base": base, "web": { "user": "b", "image": "x" }, "list": [base] })]
    );
    let root = devforge_yaml_parser::parse(text).syntax();
    let documents = documents(&root);
    let path = ["list".to_string()].map(devforge_json_schema::Step::Key);
    let list = documents[0].follow(&path).expect("list");
    let Kind::Array(items) = &list.kind else {
        panic!("a list");
    };
    assert_eq!(&text[items[0].mark.start..items[0].mark.end], "*b");
}

#[test]
fn what_a_custom_tag_makes_is_not_known() {
    let root = devforge_yaml_parser::parse("a: !Ref b\n").syntax();
    let documents = documents(&root);
    let Kind::Object(properties) = &documents[0].kind else {
        panic!("a mapping");
    };
    assert_eq!(properties[0].value.kind, Kind::Invalid);
}
