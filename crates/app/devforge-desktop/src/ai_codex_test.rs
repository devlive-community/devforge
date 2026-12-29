use super::*;

#[test]
fn items_are_calls_and_deltas_are_text() {
    let started = json!({ "item": { "type": "commandExecution", "id": "c1", "command": "ls",
        "status": "inProgress", "aggregatedOutput": null } });
    let call = update("item/started", &started).expect("call");
    assert_eq!(
        (&call["title"], &call["status"]),
        (&json!("ls"), &json!("in_progress"))
    );
    let ended = json!({ "item": { "type": "commandExecution", "id": "c1", "command": "ls",
        "status": "declined", "aggregatedOutput": "a" } });
    let call = update("item/completed", &ended).expect("call");
    assert_eq!(call["status"], "failed");
    assert_eq!(call["content"][0]["content"]["text"], "a");
    let search = json!({ "item": { "type": "webSearch", "id": "s", "query": "q" } });
    assert_eq!(
        update("item/completed", &search).expect("call")["status"],
        "completed"
    );
    let said = update(
        "item/agentMessage/delta",
        &json!({ "itemId": "m", "delta": "Hi" }),
    );
    assert_eq!(said.expect("text")["messageId"], "m");
    let plan = update(
        "turn/plan/updated",
        &json!({ "plan": [{ "step": "a", "status": "inProgress" }] }),
    );
    assert_eq!(plan.expect("plan")["entries"][0]["status"], "in_progress");
    assert_eq!(
        update(
            "item/started",
            &json!({ "item": { "type": "agentMessage" } })
        ),
        None
    );
    let change = json!({ "type": "fileChange", "changes": [{ "path": "/w/a", "diff": "" }] });
    assert_eq!(edited(&change), ["/w/a"]);
}

#[test]
fn a_turn_says_how_it_ended() {
    assert_eq!(
        done(&json!({ "status": "completed" })),
        Done::Stopped("end_turn")
    );
    assert_eq!(
        done(&json!({ "status": "interrupted" })),
        Done::Stopped("cancelled")
    );
    let failed = json!({ "status": "failed", "error": { "message": "limit" } });
    assert_eq!(done(&failed), Done::Failed("limit".into()));
}
