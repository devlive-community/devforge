use super::*;

fn step(value: Value) -> std::result::Result<Step, String> {
    let step: Step = serde_json::from_value(value).map_err(|e| e.to_string())?;
    step.check().map_err(|e| e.code().to_string())?;
    Ok(step)
}

#[test]
fn steps_are_checked_before_the_page_is_opened() {
    let fill = step(json!({ "action": "fill", "target": "Name", "text": "Ada" }));
    assert_eq!(fill.expect("fill").told(), "fill \"Name\"");
    assert!(step(json!({ "action": "press", "text": "Enter" })).is_ok());
    for wrong in [
        json!({ "action": "press", "text": "F5" }),
        json!({ "action": "click", "target": " " }),
        json!({ "action": "drag", "target": "a" }),
        json!({ "action": "click", "target": "a", "x": 1 }),
    ] {
        assert!(step(wrong.clone()).is_err(), "{wrong}");
    }
}

#[test]
fn what_is_asked_of_the_page_is_text_and_no_script() {
    let asked = asking("place", &["\"); alert(1); (\"\u{2028}"]);
    assert!(
        asked.ends_with(r#".place("\"); alert(1); (\"\u2028")"#),
        "{asked}"
    );
}

#[test]
fn problems_are_told_in_words() {
    assert_eq!(problem(&json!({ "x": 1, "y": 2 })), None);
    let several = problem(&json!({ "problem": "several", "count": 3 })).expect("several");
    assert!(several.0.starts_with("3 elements") && several.1);
    let option = problem(&json!({ "problem": "value", "options": ["A"] })).expect("option");
    assert_eq!(
        option,
        ("it has no such option, only [\"A\"]".into(), false)
    );
}
