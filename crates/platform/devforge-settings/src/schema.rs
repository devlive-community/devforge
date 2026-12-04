//! A JSON Schema subset sufficient for settings.
//!
//! Supported keywords: `type` (string or array), `enum`, `const`, `minimum`, `maximum`,
//! `exclusiveMinimum`, `exclusiveMaximum`, `multipleOf`, `minLength`, `maxLength`, `items`,
//! `minItems`, `maxItems`, `uniqueItems`, `properties`, `required`, `additionalProperties`
//! (boolean or schema), `anyOf`, `oneOf`. Other keywords (`title`, `description`, `default`,
//! `markdownDescription`, UI hints) are ignored by validation.

use devforge_base::{Error, Result};
use serde_json::{Map, Value};

/// Validates `value` against `schema`; the error carries the JSON path of the first problem.
pub fn validate(schema: &Value, value: &Value) -> Result<()> {
    check(schema, value, "$")
}

fn invalid(path: &str, rule: &str) -> Error {
    Error::new("settings.invalid-value")
        .with("path", path)
        .with("rule", rule)
}

fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    }
}

fn check(schema: &Value, value: &Value, path: &str) -> Result<()> {
    let Some(schema) = schema.as_object() else {
        // `true` accepts everything, `false` nothing.
        return if schema.as_bool() == Some(false) {
            Err(invalid(path, "false"))
        } else {
            Ok(())
        };
    };
    if let Some(kind) = schema.get("type") {
        let ok = match kind {
            Value::String(name) => type_matches(name, value),
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| type_matches(name, value)),
            _ => true,
        };
        if !ok {
            return Err(invalid(path, "type").with("expected", kind.to_string()));
        }
    }
    if let Some(Value::Array(options)) = schema.get("enum")
        && !options.contains(value)
    {
        return Err(invalid(path, "enum"));
    }
    if let Some(expected) = schema.get("const")
        && expected != value
    {
        return Err(invalid(path, "const"));
    }
    if let Some(number) = value.as_f64() {
        check_number(schema, number, path)?;
    }
    if let Some(text) = value.as_str() {
        let len = text.chars().count() as u64;
        if bound(schema, "minLength").is_some_and(|min| len < min) {
            return Err(invalid(path, "minLength"));
        }
        if bound(schema, "maxLength").is_some_and(|max| len > max) {
            return Err(invalid(path, "maxLength"));
        }
    }
    if let Some(items) = value.as_array() {
        check_array(schema, items, path)?;
    }
    if let Some(object) = value.as_object() {
        check_object(schema, object, path)?;
    }
    if let Some(Value::Array(options)) = schema.get("anyOf")
        && !options
            .iter()
            .any(|option| check(option, value, path).is_ok())
    {
        return Err(invalid(path, "anyOf"));
    }
    if let Some(Value::Array(options)) = schema.get("oneOf") {
        let matches = options
            .iter()
            .filter(|option| check(option, value, path).is_ok())
            .count();
        if matches != 1 {
            return Err(invalid(path, "oneOf"));
        }
    }
    Ok(())
}

fn bound(schema: &Map<String, Value>, key: &str) -> Option<u64> {
    schema.get(key).and_then(Value::as_u64)
}

fn check_number(schema: &Map<String, Value>, number: f64, path: &str) -> Result<()> {
    let limit = |key: &str| schema.get(key).and_then(Value::as_f64);
    if limit("minimum").is_some_and(|min| number < min) {
        return Err(invalid(path, "minimum"));
    }
    if limit("maximum").is_some_and(|max| number > max) {
        return Err(invalid(path, "maximum"));
    }
    if limit("exclusiveMinimum").is_some_and(|min| number <= min) {
        return Err(invalid(path, "exclusiveMinimum"));
    }
    if limit("exclusiveMaximum").is_some_and(|max| number >= max) {
        return Err(invalid(path, "exclusiveMaximum"));
    }
    if limit("multipleOf").is_some_and(|step| step > 0.0 && (number / step).fract().abs() > 1e-9) {
        return Err(invalid(path, "multipleOf"));
    }
    Ok(())
}

fn check_array(schema: &Map<String, Value>, items: &[Value], path: &str) -> Result<()> {
    let len = items.len() as u64;
    if bound(schema, "minItems").is_some_and(|min| len < min) {
        return Err(invalid(path, "minItems"));
    }
    if bound(schema, "maxItems").is_some_and(|max| len > max) {
        return Err(invalid(path, "maxItems"));
    }
    if schema.get("uniqueItems") == Some(&Value::Bool(true)) {
        for (index, item) in items.iter().enumerate() {
            if items[..index].contains(item) {
                return Err(invalid(&format!("{path}[{index}]"), "uniqueItems"));
            }
        }
    }
    if let Some(item_schema) = schema.get("items") {
        for (index, item) in items.iter().enumerate() {
            check(item_schema, item, &format!("{path}[{index}]"))?;
        }
    }
    Ok(())
}

fn check_object(
    schema: &Map<String, Value>,
    object: &Map<String, Value>,
    path: &str,
) -> Result<()> {
    if let Some(Value::Array(required)) = schema.get("required") {
        for name in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(name) {
                return Err(invalid(&format!("{path}.{name}"), "required"));
            }
        }
    }
    let properties = schema.get("properties").and_then(Value::as_object);
    for (name, item) in object {
        let item_path = format!("{path}.{name}");
        match properties.and_then(|props| props.get(name)) {
            Some(property) => check(property, item, &item_path)?,
            None => match schema.get("additionalProperties") {
                Some(Value::Bool(false)) => {
                    return Err(invalid(&item_path, "additionalProperties"));
                }
                Some(extra @ Value::Object(_)) => check(extra, item, &item_path)?,
                _ => {}
            },
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "schema_test.rs"]
mod tests;
