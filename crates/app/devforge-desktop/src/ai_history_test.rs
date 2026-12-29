use super::*;

fn line(value: &Value) -> String {
    format!("{value}\n")
}

#[test]
fn claude_codes_files_are_listed_and_told() {
    let temp = tempfile::tempdir().expect("temp");
    let user = |text: &str, meta: bool| {
        line(
            &json!({ "type": "user", "isMeta": meta, "message": { "role": "user", "content": text } }),
        )
    };
    let call = line(
        &json!({ "type": "assistant", "uuid": "u", "message": { "model": "m", "content": [
        { "type": "text", "text": "Done" },
        { "type": "tool_use", "id": "t", "name": "Bash", "input": { "command": "ls" } } ] } }),
    );
    let result = line(&json!({ "type": "user", "message": { "content": [
        { "type": "tool_result", "tool_use_id": "t", "content": "a" } ] } }));
    let text = [
        user("a note", true),
        user("<command-name>/clear</command-name>", false),
        user("Fix the build\nplease", false),
        call,
        result,
    ]
    .concat();
    std::fs::write(temp.path().join("a1-b2.jsonl"), &text).expect("write");
    let named = text + &line(&json!({ "type": "custom-title", "customTitle": "Builds" }));
    std::fs::write(temp.path().join("c3.jsonl"), named).expect("write");
    std::fs::write(temp.path().join("other.txt"), "x").expect("write");
    let mut titles: Vec<String> = claude_talks(temp.path())
        .into_iter()
        .map(|t| t.title)
        .collect();
    titles.sort();
    assert_eq!(titles, ["Builds", "Fix the build"]);
    let told = claude_updates(temp.path(), "a1-b2");
    let kinds: Vec<&str> = told
        .iter()
        .filter_map(|u| u["sessionUpdate"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "user_message_chunk",
            "agent_message_chunk",
            "tool_call",
            "tool_call_update"
        ]
    );
    assert!(claude_talks(&temp.path().join("none")).is_empty());
}

#[test]
fn an_id_names_no_other_file() {
    assert!(is_id("b2fd0960-a9f2"));
    for bad in ["", "../x", "a/b", "a.b", "--resume"] {
        assert!(!is_id(bad), "{bad}");
    }
    assert_eq!(folder_name(Path::new("/w/my.app_1")), "-w-my-app-1");
}

#[test]
fn the_others_answers_are_lists_too() {
    let list = json!({ "data": [
        { "id": "1", "name": null, "preview": "Hello\nthere", "updatedAt": 5 },
        { "id": "2", "name": "Named", "preview": "x" },
        { "id": "3", "preview": "" } ] });
    let titles: Vec<String> = codex_talks(&list).into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["Hello", "Named"]);
    assert_eq!(codex_talks(&list)[0].updated, 5000);
    let thread = json!({ "turns": [{ "items": [
        { "type": "userMessage", "id": "a", "content": [{ "type": "text", "text": "Hi" }] },
        { "type": "agentMessage", "id": "b", "text": "Yes" } ] }] });
    assert_eq!(codex_updates(&thread)[1]["content"]["text"], "Yes");
    let list = json!({ "sessions": [{ "sessionId": "s", "updatedAt": "1970-01-01T00:00:01Z" }] });
    let talk = Talk {
        id: "s".into(),
        title: "s".into(),
        updated: "1970-01-01T00:00:01Z".into(),
    };
    assert_eq!(acp_talks(&list), [talk]);
}
