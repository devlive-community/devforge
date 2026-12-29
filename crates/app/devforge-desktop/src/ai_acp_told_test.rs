use super::*;

#[test]
fn models_are_told_alike_for_every_agent() {
    let claude = models_of_claude(&json!({ "models": [
        { "value": "default", "displayName": "Default", "description": "" },
        { "value": "small", "displayName": "Small", "description": "Fast" } ] }));
    assert_eq!(claude.current.as_deref(), Some("default"));
    assert_eq!(claude.list[0].description, None);
    assert_eq!(claude.list[1].description.as_deref(), Some("Fast"));

    let list = json!({ "data": [
        { "model": "a", "displayName": "A", "isDefault": true, "hidden": false },
        { "model": "b", "displayName": "B", "hidden": true } ] });
    let codex = models_of_codex(&list, &Value::Null);
    assert_eq!((codex.current.as_deref(), codex.list.len()), (Some("a"), 1));
    let codex = models_of_codex(&list, &json!("own"));
    assert_eq!(codex.current.as_deref(), Some("own"));

    let options = models_of_acp(&json!({ "configOptions": [
        { "id": "mode", "category": "mode", "options": [] },
        { "id": "m", "category": "model", "currentValue": "y", "options": [
            { "value": "x", "name": "X" },
            { "group": "g", "name": "G", "options": [{ "value": "y", "name": "Y" }] } ] } ] }));
    assert_eq!(options.option.as_deref(), Some("m"));
    assert_eq!(options.current.as_deref(), Some("y"));
    let ids: Vec<&str> = options.list.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["x", "y"]);

    let list = models_of_acp(&json!({ "models": {
        "currentModelId": "x", "availableModels": [{ "modelId": "x", "name": "X" }] } }));
    assert_eq!((list.option, list.list[0].name.as_str()), (None, "X"));
    assert_eq!(models_of_acp(&json!({})), Models::default());
}

#[test]
fn what_a_session_took_is_read_from_each() {
    let claude = spent_of_claude(&json!({ "total_cost_usd": 0.5, "modelUsage": {
        "a": { "inputTokens": 1, "cacheReadInputTokens": 10, "cacheCreationInputTokens": 100, "outputTokens": 2 },
        "b": { "inputTokens": 1000, "outputTokens": 3 } } }))
    .expect("claude");
    assert_eq!((claude.input, claude.output), (Some(1111), Some(5)));
    assert_eq!(claude.currency.as_deref(), Some("USD"));
    assert_eq!(spent_of_claude(&json!({})), None);

    let codex = spent_of_codex(&json!({ "tokenUsage": {
        "total": { "inputTokens": 50, "outputTokens": 5 },
        "last": { "totalTokens": 30 }, "modelContextWindow": 100 } }))
    .expect("codex");
    assert_eq!(
        (codex.input, codex.used, codex.size),
        (Some(50), Some(30), Some(100))
    );

    let update = json!({ "sessionUpdate": "usage_update", "used": 7, "size": 9,
        "cost": { "amount": 0.1, "currency": "EUR" } });
    let acp = spent_of_acp(&update).expect("acp");
    assert_eq!((acp.used, acp.currency.as_deref()), (Some(7), Some("EUR")));
    assert_eq!(spent_of_acp(&json!({ "sessionUpdate": "plan" })), None);
}

#[test]
fn pictures_go_in_the_agents_own_form() {
    let picture = Picture {
        media_type: "image/png".into(),
        data: "AA==".into(),
    };
    let sent = |speaks| content(speaks, "look", std::slice::from_ref(&picture));
    assert_eq!(sent(Speaks::Claude)[0]["source"]["data"], "AA==");
    assert_eq!(sent(Speaks::Codex)[0]["url"], "data:image/png;base64,AA==");
    assert_eq!(sent(Speaks::Acp)[0]["mimeType"], "image/png");
    assert_eq!(sent(Speaks::Acp)[1]["text"], "look");
}
