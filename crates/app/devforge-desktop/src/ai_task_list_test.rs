use std::path::Path;

use devforge_ai::Ignore;
use devforge_base::CancellationToken;

use super::*;

fn run(value: Value) -> Result<ToolAnswer> {
    let problems = devforge_ai::schema::problems(&UpdateTasks.spec().def.input_schema, &value);
    assert!(problems.is_empty(), "{problems:?}");
    UpdateTasks.run(
        &ToolCx {
            root: Path::new("/"),
            ignore: &Ignore::default(),
            token: &CancellationToken::new(),
            open_text: &|_: &Path| None,
            tell: &|_| {},
            sandbox: devforge_ai::Confinement::default(),
        },
        &value,
    )
}

#[test]
fn the_steps_left_are_said_back() {
    let answer = run(json!({ "tasks": [
        { "title": "read", "status": "done" },
        { "title": "write", "status": "active" },
        { "title": "test", "status": "pending" },
    ] }));
    assert_eq!(answer.expect("noted").text, "Left: write; test");
    let answer = run(json!({ "tasks": [{ "title": "read", "status": "done" }] }));
    assert_eq!(answer.expect("noted").text, "All steps are done.");
}

#[test]
fn a_list_without_end_is_refused() {
    let steps: Vec<Value> = (0..=STEPS)
        .map(|n| json!({ "title": n.to_string(), "status": "pending" }))
        .collect();
    let error = run(json!({ "tasks": steps })).expect_err("too long");
    assert_eq!(error.code(), "ai.tool-input-invalid");
}
