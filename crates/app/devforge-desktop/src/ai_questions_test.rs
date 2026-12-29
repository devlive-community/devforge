use super::*;

#[test]
fn answers_are_told_by_question_and_skipped_ones_are_named() {
    let input = json!({ "questions": [
        { "question": "Which?", "options": [{ "label": "A" }, { "label": "B" }] },
        { "question": "Why?", "options": [] } ] });
    let told: Value = serde_json::from_str(&told(&input, &[vec!["B".into()]])).expect("json");
    assert_eq!(
        told,
        json!([{ "question": "Which?", "answers": ["B"] }, { "question": "Why?", "skipped": true }])
    );
}

#[test]
fn too_many_questions_are_refused() {
    let one = json!({ "question": "?", "options": [] });
    for count in [0, 5] {
        let input = json!({ "questions": vec![one.clone(); count] });
        let error = questions(&input).expect_err("count");
        assert_eq!(error.code(), "ai.tool-input-invalid");
    }
}

#[test]
fn claude_codes_questions_come_and_go_in_its_own_words() {
    let input = json!({ "questions": [
        { "question": "Which?", "header": "H", "multiSelect": true,
          "options": [{ "label": "A", "description": "a" }, { "label": "B", "description": "" }] },
        { "question": "Why?", "options": [] } ] });
    let asked = of_claude(&input);
    assert!(asked[0].multiple);
    assert_eq!(asked[0].options[1].description, None);
    let given = to_claude(&input, &[vec!["A".into(), "B".into()], vec![]]);
    assert_eq!(given["answers"], json!({ "Which?": "A, B" }));
    assert_eq!(given["questions"], input["questions"]);
}

#[test]
fn codexs_answers_go_by_id() {
    let params = json!({ "questions": [
        { "id": "q1", "header": "H", "question": "Token?", "isSecret": true, "options": null },
        { "id": "q2", "header": "H", "question": "Else?" } ] });
    assert!(of_codex(&params)[0].secret);
    let given = to_codex(&params, &[vec!["x".into()], vec![]]);
    assert_eq!(given, json!({ "answers": { "q1": { "answers": ["x"] } } }));
}
