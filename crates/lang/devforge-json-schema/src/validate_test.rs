use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::{Severity, validate};
use crate::instance::{Instance, Kind, Property, Span};
use crate::set::SchemaSet;

/// `value` as an instance whose every part has a span of its own, and the path of each span
/// (`$`, `$.a`, `$.a[0]`, `$.a#key` for a key).
fn instance(value: &Value) -> (Instance, HashMap<Span, String>) {
    fn build(
        value: &Value,
        path: String,
        next: &mut usize,
        paths: &mut HashMap<Span, String>,
    ) -> Instance {
        *next += 1;
        let span = Span::new(*next, *next + 1);
        paths.insert(span, path.clone());
        let kind = match value {
            Value::Null => Kind::Null,
            Value::Bool(b) => Kind::Bool(*b),
            Value::Number(n) => Kind::Number(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => Kind::String(s.clone()),
            Value::Array(items) => Kind::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| build(v, format!("{path}[{i}]"), next, paths))
                    .collect(),
            ),
            Value::Object(map) => Kind::Object(
                map.iter()
                    .map(|(k, v)| {
                        *next += 1;
                        let key_span = Span::new(*next, *next + 1);
                        paths.insert(key_span, format!("{path}.{k}#key"));
                        Property {
                            key: k.clone(),
                            key_span,
                            value: build(v, format!("{path}.{k}"), next, paths),
                        }
                    })
                    .collect(),
            ),
        };
        Instance {
            span,
            mark: span,
            kind,
        }
    }
    let mut paths = HashMap::new();
    let instance = build(value, "$".into(), &mut 0, &mut paths);
    (instance, paths)
}

/// The problems of `value` under `schema`, as `path key params`.
fn problems(schema: Value, value: Value) -> Vec<String> {
    let mut set = SchemaSet::new();
    set.insert("https://example.com/s.json", Arc::new(schema));
    let (instance, paths) = instance(&value);
    let mut found = validate(&set, "https://example.com/s.json", &instance).problems;
    // By path: the order of an object's members depends on how serde_json keeps maps (sorted,
    // or as written when a crate in the build turns `preserve_order` on).
    found.sort_by(|a, b| paths[&a.span].cmp(&paths[&b.span]));
    found
        .iter()
        .map(|p| {
            let params: Vec<String> = p.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{} {} {}", paths[&p.span], p.key, params.join(","))
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn types_enums_and_constants() {
    let schema = json!({"properties": {
        "a": {"type": "integer"},
        "b": {"type": ["string", "null"]},
        "c": {"enum": ["x", 1]},
        "d": {"const": 2},
    }});
    assert!(
        problems(
            schema.clone(),
            json!({"a": 1.0, "b": null, "c": 1, "d": 2.0})
        )
        .is_empty()
    );
    assert_eq!(
        problems(schema, json!({"a": 1.5, "b": 1, "c": "y", "d": 3})),
        [
            "$.a json.schema.type expected=integer",
            "$.b json.schema.type expected=string | null",
            "$.c json.schema.enum values=\"x\", 1",
            "$.d json.schema.const value=2",
        ]
    );
}

#[test]
fn numbers_strings_and_arrays_have_limits() {
    let schema = json!({"properties": {
        "n": {"minimum": 1, "exclusiveMaximum": 10, "multipleOf": 0.5},
        "old": {"maximum": 5, "exclusiveMaximum": true},
        "s": {"minLength": 2, "maxLength": 3, "pattern": "^[a-z]+$"},
        "l": {"minItems": 1, "maxItems": 2, "uniqueItems": true},
    }});
    assert_eq!(
        problems(
            schema,
            json!({"n": 10.25, "old": 5, "s": "ABCD", "l": [1, 1, 1]})
        ),
        // In text order: the test lays the keys out sorted.
        [
            "$.l json.schema.max-items limit=2",
            "$.l[1] json.schema.unique-items",
            "$.l[2] json.schema.unique-items",
            "$.n json.schema.exclusive-maximum limit=10",
            "$.n json.schema.multiple-of limit=0.5",
            "$.old json.schema.exclusive-maximum limit=5",
            "$.s json.schema.max-length limit=3",
            "$.s json.schema.pattern pattern=^[a-z]+$",
        ]
    );
}

#[test]
fn objects_say_what_is_missing_and_what_is_not_allowed() {
    let schema = json!({
        "required": ["name", "version"],
        "properties": {"name": {"type": "string"}, "gone": false},
        "patternProperties": {"^x-": {"type": "boolean"}},
        "additionalProperties": false,
        "dependentRequired": {"name": ["license"]},
    });
    assert_eq!(
        problems(
            schema,
            json!({"name": "a", "x-y": 1, "other": 1, "gone": 1})
        ),
        [
            "$ json.schema.dependency name=name,needs=license",
            "$ json.schema.required name=version",
            "$.gone#key json.schema.property-not-allowed name=gone",
            "$.other#key json.schema.property-not-allowed name=other",
            "$.x-y json.schema.type expected=boolean",
        ]
    );
}

#[test]
fn tuples_and_the_items_after_them() {
    let draft7 = json!({"items": [{"type": "string"}], "additionalItems": false});
    assert_eq!(
        problems(draft7, json!(["a", 1])),
        ["$[1] json.schema.additional-items limit=1"]
    );
    let draft2020 = json!({"prefixItems": [{"type": "string"}], "items": {"type": "number"}, "contains": {"const": 3}});
    assert_eq!(
        problems(draft2020, json!([1, "b"])),
        [
            "$ json.schema.contains",
            "$[0] json.schema.type expected=string",
            "$[1] json.schema.type expected=number",
        ]
    );
}

#[test]
fn alternatives_report_the_closest_branch() {
    let schema = json!({"properties": {"v": {"anyOf": [
        {"type": "string"},
        {"type": "object", "required": ["a"], "properties": {"a": {"type": "number"}}},
    ]}}});
    assert!(problems(schema.clone(), json!({"v": "x"})).is_empty());
    assert_eq!(
        problems(schema.clone(), json!({"v": true})),
        ["$.v json.schema.type expected=string | object"]
    );
    assert_eq!(
        problems(schema, json!({"v": {"a": "no"}})),
        ["$.v.a json.schema.type expected=number"]
    );
    let one = json!({"oneOf": [{"type": "integer"}, {"minimum": 0}]});
    assert_eq!(problems(one, json!(3)), ["$ json.schema.one-of"]);
}

#[test]
fn conditions_negation_and_custom_messages() {
    let schema = json!({
        "if": {"properties": {"kind": {"const": "a"}}},
        "then": {"required": ["a"]},
        "else": {"required": ["b"]},
        "properties": {
            "x": {"not": {"type": "null"}},
            "y": {"type": "string", "errorMessage": "Use a name."},
            "z": {"pattern": "^v", "patternErrorMessage": "Start with v."},
        },
    });
    assert_eq!(
        problems(schema, json!({"kind": "a", "x": null, "y": 1, "z": "w"})),
        [
            "$ json.schema.required name=a",
            "$.x json.schema.not",
            "$.y json.schema.custom message=Use a name.",
            "$.z json.schema.custom message=Start with v.",
        ]
    );
}

#[test]
fn references_reach_definitions_ids_anchors_and_other_documents() {
    let schema = json!({
        "$id": "https://example.com/s.json",
        "properties": {
            "a": {"$ref": "#/definitions/pos"},
            "b": {"$ref": "#/$defs/named"},
            "c": {"$ref": "#here"},
            "d": {"$ref": "item.json"},
            "e": {"$ref": "https://other.example/far.json#/x"},
            "f": {"$ref": "#"},
        },
        "definitions": {"pos": {"minimum": 0}},
        "$defs": {"named": {"$id": "named.json", "type": "string"}, "anchored": {"$anchor": "here", "type": "boolean"}},
    });
    let mut set = SchemaSet::new();
    set.insert("https://example.com/s.json", Arc::new(schema));
    set.insert(
        "https://example.com/item.json",
        Arc::new(json!({"type": "array"})),
    );
    let (instance, paths) =
        instance(&json!({"a": -1, "b": 1, "c": 1, "d": 1, "e": 1, "f": {"a": -2}}));
    let outcome = validate(&set, "https://example.com/s.json", &instance);
    let found: Vec<String> = outcome
        .problems
        .iter()
        .map(|p| format!("{} {}", paths[&p.span], p.key))
        .collect();
    assert_eq!(
        found,
        [
            "$.a json.schema.minimum",
            "$.b json.schema.type",
            "$.c json.schema.type",
            "$.d json.schema.type",
            "$.f.a json.schema.minimum",
        ]
    );
    assert_eq!(outcome.missing, ["https://other.example/far.json"]);
}

#[test]
fn what_no_part_of_a_schema_knows_is_not_evaluated() {
    let schema = json!({
        "$defs": { "base": { "properties": { "image": { "type": "string" } } } },
        "allOf": [{ "$ref": "#/$defs/base" }],
        "anyOf": [
            { "required": ["build"], "properties": { "build": {}, "args": {} } },
            { "properties": { "image": {} } },
        ],
        "patternProperties": { "^x-": {} },
        "unevaluatedProperties": false,
    });
    let given = json!({ "image": "a", "x-mine": 1, "args": 2 });
    assert_eq!(
        problems(schema.clone(), given),
        ["$.args#key json.schema.property-not-allowed name=args"]
    );
    let given = json!({ "image": "a", "build": ".", "args": 2 });
    assert!(problems(schema, given).is_empty());
    // A part that is not loaded may know the rest.
    let far = json!({ "$ref": "https://other.example/far.json", "unevaluatedProperties": false });
    assert!(problems(far, json!({ "a": 1 })).is_empty());
}

#[test]
fn deprecation_is_information() {
    let mut set = SchemaSet::new();
    set.insert(
        "s",
        Arc::new(json!({"properties": {"old": {"deprecationMessage": "Use new."}}})),
    );
    let (instance, _) = instance(&json!({"old": 1}));
    let outcome = validate(&set, "s", &instance);
    assert_eq!(outcome.problems.len(), 1);
    assert_eq!(outcome.problems[0].severity, Severity::Info);
    assert_eq!(outcome.problems[0].key, "json.schema.deprecated-message");
}

#[test]
fn a_schema_that_refers_only_to_itself_ends() {
    let mut set = SchemaSet::new();
    set.insert(
        "s",
        Arc::new(json!({"$ref": "#", "anyOf": [{"$ref": "#"}]})),
    );
    let (instance, _) = instance(&json!([1, [2, [3]]]));
    assert!(validate(&set, "s", &instance).problems.is_empty());
}

#[test]
fn an_unknown_schema_is_missing_not_a_problem() {
    let set = SchemaSet::new();
    let (instance, _) = instance(&json!({}));
    let outcome = validate(&set, "https://example.com/none.json", &instance);
    assert!(outcome.problems.is_empty());
    assert_eq!(outcome.missing, ["https://example.com/none.json"]);
}
