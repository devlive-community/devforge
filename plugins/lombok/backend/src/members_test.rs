use serde_json::json;

use super::*;

fn field(name: &str, ty: &str, modifiers: &[&str], annotations: &[&str]) -> serde_json::Value {
    json!({
        "name": name,
        "type": ty,
        "modifiers": modifiers,
        "annotations": annotations.iter().map(|a| annotation(a)).collect::<Vec<_>>(),
    })
}

/// `Name` or `Name(key=value;key=value)`.
fn annotation(text: &str) -> serde_json::Value {
    let (name, arguments) = text.split_once('(').unwrap_or((text, ""));
    let arguments: serde_json::Map<String, serde_json::Value> = arguments
        .trim_end_matches(')')
        .split(';')
        .filter(|a| !a.is_empty())
        .filter_map(|a| a.split_once('='))
        .map(|(k, v)| (k.to_string(), json!(v)))
        .collect();
    json!({ "name": name, "arguments": arguments })
}

fn generated(imports: &[&str], ty: serde_json::Value) -> Vec<String> {
    generated_with(imports, ty, &Config::default())
}

fn generated_with(imports: &[&str], ty: serde_json::Value, config: &Config) -> Vec<String> {
    let request: Request = serde_json::from_value(json!({
        "path": "/p/A.java",
        "imports": imports,
        "types": [ty],
    }))
    .expect("request");
    members(&request, config)
        .into_iter()
        .flat_map(|(_, text)| text.lines().map(str::to_string).collect::<Vec<_>>())
        .collect()
}

#[test]
fn data_gives_accessors_constructor_and_object_methods() {
    let lines = generated(
        &["lombok.*"],
        json!({
            "name": "User", "kind": "class",
            "annotations": [annotation("Data")],
            "fields": [
                field("id", "long", &["private", "final"], &[]),
                field("name", "String", &["private"], &[]),
                field("active", "boolean", &["private"], &[]),
                field("isAdmin", "boolean", &["private"], &[]),
                field("COUNT", "int", &["private", "static"], &[]),
            ],
            "methods": [{ "name": "getName", "parameters": [] }],
        }),
    );
    assert_eq!(
        lines,
        [
            "public long getId() {}",
            "public boolean isActive() {}",
            "public boolean isAdmin() {}",
            "public void setName(String name) {}",
            "public void setActive(boolean active) {}",
            "public void setAdmin(boolean isAdmin) {}",
            "public String toString() {}",
            "public boolean equals(Object o) {}",
            "public int hashCode() {}",
            "protected boolean canEqual(Object other) {}",
            "public User(long id) {}",
        ]
    );
}

#[test]
fn annotations_count_only_when_lombok_s() {
    let ty = json!({
        "name": "A", "kind": "class",
        "annotations": [annotation("Getter")],
        "fields": [field("x", "int", &["private"], &[])],
    });
    assert!(generated(&["com.example.Getter"], ty.clone()).is_empty());
    assert_eq!(generated(&["lombok.Getter"], ty), ["public int getX() {}"]);
    let qualified = json!({
        "name": "A", "kind": "class",
        "annotations": [annotation("lombok.Getter")],
        "fields": [field("x", "int", &["private"], &[])],
    });
    assert_eq!(generated(&[], qualified), ["public int getX() {}"]);
}

#[test]
fn access_levels_and_field_annotations_are_followed() {
    let lines = generated(
        &["lombok.*"],
        json!({
            "name": "A", "kind": "class",
            "annotations": [annotation("Getter(value=AccessLevel.PROTECTED)")],
            "fields": [
                field("a", "int", &[], &[]),
                field("b", "int", &[], &["Getter(value=lombok.AccessLevel.NONE)"]),
                field("c", "int", &["static"], &["Getter", "Setter(value=AccessLevel.PRIVATE)"]),
            ],
        }),
    );
    assert_eq!(
        lines,
        [
            "protected int getA() {}",
            "public static int getC() {}",
            "private static void setC(int c) {}",
        ]
    );
}

#[test]
fn accessors_follow_config_and_annotation() {
    let config = Config {
        prefix: vec!["m".into()],
        ..Config::default()
    };
    let ty = json!({
        "name": "A", "kind": "class",
        "annotations": [annotation("Getter"), annotation("Setter")],
        "fields": [field("mName", "String", &[], &[]), field("other", "int", &[], &[])],
    });
    // A prefix set: fields without it get no accessors.
    assert_eq!(
        generated_with(&["lombok.*"], ty, &config),
        [
            "public String getName() {}",
            "public void setName(String mName) {}"
        ]
    );
    let fluent = json!({
        "name": "Box", "kind": "class",
        "typeParameters": ["T extends Comparable<T>"],
        "annotations": [annotation("Getter"), annotation("Setter"), annotation("Accessors(fluent=true)")],
        "fields": [field("value", "T", &[], &[])],
    });
    assert_eq!(
        generated(&["lombok.*", "lombok.experimental.Accessors"], fluent),
        ["public T value() {}", "public Box<T> value(T value) {}"]
    );
}

#[test]
fn value_gives_getters_all_args_and_object_methods() {
    let lines = generated(
        &["lombok.Value"],
        json!({
            "name": "Point", "kind": "class",
            "annotations": [annotation("Value(staticConstructor=\"of\")")],
            "fields": [field("x", "int", &["private"], &[]), field("y", "int", &["private"], &[])],
        }),
    );
    assert!(lines.contains(&"public int getX() {}".to_string()));
    assert!(!lines.iter().any(|l| l.contains("setX")));
    assert!(lines.contains(&"private Point(int x, int y) {}".to_string()));
    assert!(lines.contains(&"public static Point of(int x, int y) {}".to_string()));
}

#[test]
fn constructors_are_made_unless_declared() {
    let lines = generated(
        &["lombok.*"],
        json!({
            "name": "A", "kind": "class",
            "annotations": [
                annotation("NoArgsConstructor(access=AccessLevel.PRIVATE)"),
                annotation("RequiredArgsConstructor"),
                annotation("AllArgsConstructor"),
            ],
            "fields": [
                field("a", "String", &["final"], &[]),
                field("b", "int", &[], &["NonNull"]),
                field("c", "int", &["final"], &[]),
            ],
            "methods": [{ "name": "A", "parameters": ["String", "int", "int"], "constructor": true }],
        }),
    );
    // The all-args one is declared; required args are a, b and c.
    assert_eq!(lines, ["private A() {}"]);
}

#[test]
fn builders_have_a_setter_per_field_and_singulars() {
    let lines = generated(
        &["lombok.Builder", "lombok.Singular"],
        json!({
            "name": "Order.Line", "kind": "class",
            "typeParameters": ["T"],
            "annotations": [annotation("Builder(toBuilder=true)")],
            "fields": [
                field("item", "T", &["private"], &[]),
                field("tags", "List<String>", &["private"], &["Singular"]),
                field("prices", "Map<String, Integer>", &["private"], &["Singular(value=\"price\")"]),
                field("KIND", "String", &["static", "final"], &[]),
            ],
        }),
    );
    assert_eq!(
        lines,
        [
            "public static <T> LineBuilder<T> builder() {}",
            "public LineBuilder<T> toBuilder() {}",
            "public static class LineBuilder<T> {",
            "LineBuilder() {}",
            "public LineBuilder<T> item(T item) {}",
            "public LineBuilder<T> tag(String tag) {}",
            "public LineBuilder<T> tags(List<String> tags) {}",
            "public LineBuilder<T> clearTags() {}",
            "public LineBuilder<T> price(String priceKey, Integer priceValue) {}",
            "public LineBuilder<T> prices(Map<String, Integer> prices) {}",
            "public LineBuilder<T> clearPrices() {}",
            "public Line<T> build() {}",
            "public String toString() {}",
            "}",
            "Line(T item, List<String> tags, Map<String, Integer> prices) {}",
        ]
    );
}

#[test]
fn records_get_builders_and_withers() {
    let lines = generated(
        &["lombok.*"],
        json!({
            "name": "P", "kind": "record",
            "annotations": [annotation("Builder(setterPrefix=\"with\";builderMethodName=\"create\")"), annotation("With")],
            "components": [field("x", "int", &[], &[])],
        }),
    );
    assert_eq!(
        lines,
        [
            "public P withX(int x) {}",
            "public static PBuilder create() {}",
            "public static class PBuilder {",
            "PBuilder() {}",
            "public PBuilder withX(int x) {}",
            "public P build() {}",
            "public String toString() {}",
            "}",
        ]
    );
}

#[test]
fn loggers_and_field_name_constants() {
    let config = Config {
        log_field: "LOG".into(),
        ..Config::default()
    };
    let lines = generated_with(
        &[
            "lombok.extern.slf4j.Slf4j",
            "lombok.experimental.FieldNameConstants",
        ],
        json!({
            "name": "S", "kind": "class",
            "annotations": [annotation("Slf4j"), annotation("FieldNameConstants")],
            "fields": [field("name", "String", &[], &[])],
        }),
        &config,
    );
    assert_eq!(
        lines,
        [
            "private static final org.slf4j.Logger LOG;",
            "public static final class Fields {",
            "public static final String name = \"name\";",
            "}",
        ]
    );
}

#[test]
fn element_types_are_read_from_generics() {
    assert_eq!(
        element_types("Map<String, List<Integer>>"),
        ["String", "List<Integer>"]
    );
    assert_eq!(element_types("Set<? extends Number>"), ["Number"]);
    assert!(element_types("String").is_empty());
}

#[test]
fn a_builder_s_constructor_replaces_the_data_one() {
    let lines = generated(
        &["lombok.*"],
        json!({
            "name": "A", "kind": "class",
            "annotations": [annotation("Data"), annotation("Builder")],
            "fields": [field("a", "String", &["private", "final"], &[]), field("b", "int", &["private"], &[])],
        }),
    );
    let constructors: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("A(") || l.starts_with("public A("))
        .collect();
    assert_eq!(constructors, ["A(String a, int b) {}"]);
}
