use super::*;

fn source(path: &str, text: &str) -> Arc<Source> {
    Arc::new(Source::new(Path::new(path), text))
}

#[test]
fn what_is_added_to_a_type_belongs_to_it_and_the_nearest_counts() {
    let schema = Schema::new(&[
        source("/p/a/q.graphql", "{ me }"),
        source("/p/b/s.graphql", "type User { b: Int }"),
        source("/p/a/more.graphql", "extend type User { age: Int }"),
        source(
            "/p/a/s.graphql",
            "schema { query: Root }\ntype Root { me: User }\ntype User { a: Int }",
        ),
    ]);
    let names: Vec<&str> = schema.types["User"]
        .members
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["a", "age"]);
    assert_eq!(
        schema.root("query").map(|ty| ty.name.as_str()),
        Some("Root")
    );
    assert!(schema.root("mutation").is_none());
}

#[test]
fn a_saved_introspection_answer_is_a_schema() {
    let answer = r#"{"data": {"__schema": {"queryType": {"name": "Query"}, "types": [
        {"kind": "OBJECT", "name": "Query", "interfaces": [], "fields": [
            {"name": "user", "description": "One.", "isDeprecated": true,
             "args": [{"name": "id", "defaultValue": null,
                       "type": {"kind": "NON_NULL", "ofType": {"kind": "SCALAR", "name": "ID"}}}],
             "type": {"kind": "LIST", "ofType": {"kind": "OBJECT", "name": "User"}}}]},
        {"kind": "OBJECT", "name": "User", "interfaces": [{"name": "Node"}],
         "fields": [{"name": "id", "args": [], "type": {"kind": "SCALAR", "name": "ID"}}]},
        {"kind": "INTERFACE", "name": "Node",
         "fields": [{"name": "id", "args": [], "type": {"kind": "SCALAR", "name": "ID"}}]},
        {"kind": "ENUM", "name": "Role", "enumValues": [{"name": "ADMIN"}]},
        {"kind": "SCALAR", "name": "ID"}, {"kind": "OBJECT", "name": "__Type"}]}}}"#;
    let read = source("/p/schema.json", answer);
    assert_eq!(read.file.mistakes, []);
    assert!(!read.written);
    let schema = Schema::new(&[read]);
    let user = schema.types["Query"].member("user").expect("a field");
    assert_eq!(
        (user.shown.as_str(), user.about.as_str()),
        ("[User]", "One.")
    );
    assert!(user.deprecated && user.args[0].required);
    assert_eq!(schema.possible("Node"), ["User"]);
    assert!(schema.types["Role"].member("ADMIN").is_some());
    assert!(
        !source("/p/schema.json", "{\"type\": \"object\"}")
            .text
            .contains("type")
    );
}
