use serde_json::json;

use super::*;
use crate::agent::Risk;

fn tool(name: &str, about: &str) -> ToolSpec {
    ToolSpec {
        def: ToolDef {
            name: name.into(),
            description: about.into(),
            input_schema: json!({ "type": "object", "properties": { "id": { "type": "string" } } }),
        },
        risk: Risk::Execute,
    }
}

#[test]
fn tools_are_found_by_name_and_by_what_they_do() {
    let all = [
        tool("shop__order_get", "Reads one order."),
        tool("shop__order_list", "Lists the orders of a customer."),
        tool("mail__send", "Sends a letter to a customer."),
    ];
    let later: Vec<&ToolSpec> = all.iter().collect();
    let named = found(&later, "mail__send, shop__order_get");
    assert!(named.content.starts_with("mail__send\nSends a letter"));
    assert!(named.content.contains("shop__order_get"));
    assert!(!named.content.contains("order_list"));
    assert!(named.content.contains(r#""id":{"type":"string"}"#));
    // A word of the name counts more than one of the description.
    let worded = found(&later, "Order customer").content;
    assert!(worded.starts_with("shop__order_list"), "{worded}");
    assert!(found(&later, "weather").is_error);
    let many: Vec<ToolSpec> = (0..12).map(|n| tool(&format!("t{n}"), "same")).collect();
    let many: Vec<&ToolSpec> = many.iter().collect();
    assert!(found(&many, "same").content.contains("(4 more fit"));
    assert!(size(&later) > 10);
}

#[test]
fn a_call_through_use_tool_is_one_of_the_tool_inside() {
    let given = json!({ "name": "mail__send", "input": { "to": "a" } });
    assert_eq!(
        meant(USE, &given),
        ("mail__send".to_string(), json!({ "to": "a" }))
    );
    let text = json!({ "name": "mail__send", "input": "{\"to\": \"a\"}" });
    assert_eq!(meant(USE, &text).1, json!({ "to": "a" }));
    assert_eq!(meant(USE, &json!({ "name": "x" })).1, json!({}));
    assert_eq!(meant("other", &given), ("other".to_string(), given));
}
