use serde_json::json;

use super::*;

fn asked(args: &[&str]) -> std::result::Result<Option<Asked>, String> {
    parse(&args.iter().map(ToString::to_string).collect::<Vec<_>>())
}

#[test]
fn options_and_the_task_are_told_apart() {
    let found = asked(&["--mode", "edit", "--output", "json", "fix", "the tests"]);
    let found = found.expect("right").expect("a task");
    assert_eq!(found.task, "fix the tests");
    assert_eq!(found.mode.as_deref(), Some("edit"));
    assert_eq!(found.output, Output::Json);
    assert!(!found.commands);
    let dashes = asked(&["--", "--mode"]).expect("right").expect("a task");
    assert_eq!(dashes.task, "--mode");
    assert_eq!(asked(&["x", "--help"]), Ok(None));
    for wrong in [
        &["--mode", "auto", "x"][..],
        &["--mode"],
        &["--else", "x"],
        &["--session", "x", "y"],
        &["--goal", "make", "x"],
        &["--commands", "x"],
        &[],
    ] {
        assert!(asked(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_model_is_named_with_its_provider() {
    let known = ["org.x.ai.local".to_string(), "org.x.ai.custom".to_string()];
    let route = route_of("custom/a/b", &known).expect("known");
    assert_eq!(
        route,
        json!({ "provider": "org.x.ai.custom", "model": "a/b" })
    );
    assert!(route_of("org.x.ai.local/m", &known).is_ok());
    for wrong in ["m", "other/m", "local/"] {
        assert!(route_of(wrong, &known).is_err(), "{wrong}");
    }
}

#[test]
fn calls_have_leave_only_for_what_was_said_first() {
    let call = |name: &str, risk: &str| json!({ "name": name, "risk": risk });
    let of = |mode: &str, commands: bool| Asked {
        mode: Some(mode.into()),
        commands,
        ..Asked::default()
    };
    assert!(allowed(&of("edit", false), &call("edit_file", "edit")));
    assert!(!allowed(&of("ask", true), &call("edit_file", "edit")));
    let command = call("terminal_command", "execute");
    assert!(!allowed(&of("edit", false), &command));
    assert!(allowed(&of("edit", true), &command));
    for asks in [crate::ai_questions::TOOL, crate::ai_spending::ASKED] {
        assert!(!allowed(&of("edit", true), &call(asks, "read")), "{asks}");
    }
}
