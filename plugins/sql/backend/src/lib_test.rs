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
