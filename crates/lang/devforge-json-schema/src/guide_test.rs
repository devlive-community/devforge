use std::sync::Arc;

use serde_json::json;

use super::{Guide, Step};
use crate::set::SchemaSet;

const URL: &str = "https://s.example/a.json";

fn set() -> SchemaSet {
    let mut set = SchemaSet::new();
    let schema = json!({
        "$ref": "#/$defs/root",
        "$defs": {
            "root": {
                "properties": {
                    "name": { "type": "string", "description": "What it is called" },
                    "level": { "enum": ["low", "high"], "enumDescriptions": ["Little"], "default": "low" },
                    "parts": { "type": "array", "items": { "$ref": "#/$defs/part" } },
                    "gone": false,
                    "far": { "$ref": "other.json" },
                },
                "required": ["name"],
                "patternProperties": { "^x-": { "title": "Extra" } },
            },
            "part": {
                "anyOf": [
                    { "type": "string" },
                    { "type": "object", "properties": { "path": { "type": "string" }, "parts": { "$ref": "#/$defs/root/properties/parts" } } },
                    { "properties": { "path": { "deprecated": true }, "url": {} } },
                ]
            },
        },
    });
    set.insert(URL, Arc::new(schema));
    set
}

fn key(name: &str) -> Step {
    Step::Key(name.to_string())
}

#[test]
fn properties_come_from_references_and_alternatives() {
    let set = set();
    let guide = Guide::new(&set, URL);
    let names = |path: &[Step]| -> Vec<String> {
        let members = guide.members(path).into_iter();
        members
            .map(|m| m.name + if m.required { "!" } else { "" })
            .collect()
    };
    assert_eq!(names(&[]), ["far", "level", "name!", "parts"]);
    let part = [key("parts"), Step::Item(3)];
    assert_eq!(names(&part), ["parts", "path", "url"]);
    let deeper = [key("parts"), Step::Item(0), key("parts"), Step::Item(1)];
    assert_eq!(names(&deeper), ["parts", "path", "url"]);
    let path = &guide.members(&part)[1];
    assert!(path.about.deprecated);
    assert_eq!(path.about.types, ["string"]);
    assert_eq!(guide.missing(), ["https://s.example/other.json"]);
}

#[test]
fn a_value_is_described() {
    let set = set();
    let guide = Guide::new(&set, URL);
    let level = guide.about(&[key("level")]).expect("known");
    assert_eq!(
        level.values,
        [(json!("low"), Some("Little".into())), (json!("high"), None)]
    );
    assert_eq!(level.default, Some(json!("low")));
    let name = guide.about(&[key("name")]).expect("known");
    assert_eq!(name.description.as_deref(), Some("What it is called"));
    let extra = guide.about(&[key("x-a")]).expect("known");
    assert_eq!(extra.title.as_deref(), Some("Extra"));
    assert_eq!(guide.about(&[key("nothing")]), None);
}
