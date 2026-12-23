use serde_json::json;

use super::SqlPlugin;

#[test]
fn a_table_leads_to_the_projects_script() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let schema = root.join("schema.sql");
    std::fs::write(&schema, "CREATE TABLE users (id int);").expect("write");
    let text = "SELECT id FROM users;";
    let ask = |method: &str, offset: usize| {
        SqlPlugin::default()
            .answer(
                method,
                json!({ "path": root.join("q/a.sql"), "text": text, "offset": offset }),
                None,
                |folder| folder == root,
                &Default::default(),
            )
            .expect("an answer")
    };
    assert_eq!(
        ask("definition", 16),
        json!([{ "path": schema, "start": 13, "end": 18 }])
    );
    assert_eq!(
        ask("hover", 7),
        json!({ "markdown": "```sql\nusers.id int\n```", "start": 7, "end": 9 })
    );
    let items = ask("completion", 7);
    assert_eq!(items["items"][0]["label"], "id");
    assert_eq!(items["items"][0]["detail"], "int · users");
}

#[test]
fn escapes_of_a_string_keep_their_place() {
    let text = r#"select \"a\"\n  from t where x like 'a\%'"#;
    let sql = super::as_sql(text);
    assert_eq!(sql, r#"select  "a "    from t where x like 'a\%'"#);
    assert_eq!(sql.len(), text.len());
}

#[test]
fn injected_text_takes_its_tables_from_the_project() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    std::fs::write(
        root.join("schema.sql"),
        "CREATE TABLE users (id int, name text);",
    )
    .expect("write");
    // As a mapper's tags leave it: no WHERE, and a bracket another piece closes.
    let text = "select * from users u   and u. = #{id} and id in (";
    let items = SqlPlugin::default()
        .answer(
            "completion",
            json!({
                "path": root.join("UserMapper.xml#0"),
                "text": text,
                "offset": text.find(" = ").expect("place"),
                "injected": true,
            }),
            None,
            |folder| folder == root,
            &Default::default(),
        )
        .expect("an answer");
    let labels: Vec<_> = items["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["label"].clone())
        .collect();
    assert_eq!(labels, ["id", "name"]);
}

#[test]
fn a_script_is_formatted_or_the_reason_given() {
    let style = devforge_sql_ide::Style::default();
    assert_eq!(
        super::formatted(json!({ "text": "select  1" }), None, &style).expect("an answer"),
        json!({ "text": "select 1\n" })
    );
    assert_eq!(
        super::formatted(json!({ "text": "select (1" }), None, &style).expect("an answer"),
        json!({ "reason": "format.unclosed" })
    );
}
