use super::*;

#[test]
fn a_program_is_found_and_its_file_is_run() {
    assert_eq!(
        places("# toy\nmain\n"),
        [json!({ "line": 1, "name": "main" })]
    );
    let project = Path::new("work");
    assert_eq!(
        configuration(project, &project.join("hello.toy")),
        Some(json!({ "name": "hello.toy", "options": { "file": "hello.toy" } }))
    );
    assert_eq!(configuration(project, Path::new("hello.toy")), None);
}
