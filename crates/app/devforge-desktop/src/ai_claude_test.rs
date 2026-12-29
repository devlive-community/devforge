use super::*;

#[test]
fn what_it_says_and_does_is_told_the_protocols_way() {
    let piece = json!({ "type": "stream_event", "parent_tool_use_id": null,
        "event": { "type": "content_block_delta", "delta": { "type": "text_delta", "text": "Hi" } } });
    assert_eq!(
        updates(&piece),
        [
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Hi" } })
        ]
    );
    let call = json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "model": "m", "content": [
        { "type": "text", "text": "Hi" },
        { "type": "tool_use", "id": "t1", "name": "Edit", "input": { "file_path": "/w/a.txt" } } ] } });
    let told = updates(&call);
    assert_eq!(told.len(), 1, "text came in pieces before");
    assert_eq!(told[0]["title"], "Edit: /w/a.txt");
    let (id, name, input) = calls(&call).next().expect("call");
    assert_eq!((id, edited(name, input)), ("t1", Some("/w/a.txt")));
    let result = json!({ "type": "user", "parent_tool_use_id": null, "message": { "content": [
        { "type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": [{ "type": "text", "text": "no" }] } ] } });
    assert_eq!(updates(&result)[0]["status"], "failed");
    assert_eq!(results(&result).next(), Some(("t1", true, "no".into())));
    // A sub-agent's own work is not shown.
    let mut inner = call.clone();
    inner["parent_tool_use_id"] = json!("t0");
    assert!(updates(&inner).is_empty());
}

#[test]
fn a_turn_ends_well_or_with_the_programs_words() {
    assert_eq!(done(&json!({ "type": "system" })), None);
    let result = |subtype: &str, error: bool| {
        done(
            &json!({ "type": "result", "subtype": subtype, "is_error": error, "result": "Please run /login" }),
        )
    };
    assert_eq!(result("success", false), Some(Done::Stopped("end_turn")));
    assert_eq!(
        result("error_max_turns", true),
        Some(Done::Stopped("max_turn_requests"))
    );
    assert_eq!(
        result("success", true),
        Some(Done::Failed("Please run /login".into()))
    );
}
