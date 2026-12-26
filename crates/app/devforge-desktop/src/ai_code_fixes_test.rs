use super::*;
use crate::ai_code_tools::tests::{MAIN, edits, fake};

fn started() -> crate::ai_code_tools::Report {
    crate::ai_code_tools::Report::default()
}

#[test]
fn code_is_extracted_from_where_it_is() {
    let fake = fake(|root| edits(&root.join("main.rs"), json!([])), started());
    let asked = json!({
        "path": "main.rs", "code": " twice(); ", "into": "method", "name": "again"
    });
    let answer = fake.run("extract_code", asked).expect("extracted");
    assert_eq!(answer.text, "Changed 1 file(s):\nmain.rs");
    assert!(answer.undo.is_some());
    let at = MAIN.find("twice();").expect("there");
    let seen = fake.seen.lock().expect("seen");
    let wanted = Question::Extract {
        end: at + "twice();".len(),
        into: "method",
        name: "again".into(),
        all: false,
    };
    assert_eq!((seen.asked[0].1, &seen.asked[0].2), (at, &wanted));
}

#[test]
fn code_there_more_than_once_is_told_apart_by_its_line() {
    let at = |code: &str, line| piece(MAIN, code, line, "a").map_err(|e| e.code().to_string());
    let used = MAIN.find("twice();").expect("used");
    assert_eq!(at("twice", Some(3)), Ok(used));
    assert_eq!(at("twice", None), Err("ai.tool-edit-ambiguous".into()));
    assert_eq!(at("twice", Some(2)), Err("ai.tool-edit-not-found".into()));
    assert_eq!(at("thrice", None), Err("ai.tool-edit-not-found".into()));
    // The line may be told wrong when there is only one.
    assert_eq!(at("twice();", Some(9)), Ok(used));
}

#[test]
fn fixes_are_listed_and_the_chosen_one_is_made() {
    let fixes = json!({ "fixes": [{ "id": "import:a.B", "title": "Import a.B" }] });
    let list = fake(move |_| fixes.clone(), started());
    let asked = json!({ "path": "main.rs", "line": 3 });
    let answer = list.run("fix_problem", asked.clone()).expect("listed");
    assert_eq!(answer.text, "- import:a.B: Import a.B");
    let line = MAIN.find("    twice();").expect("line");
    assert_eq!(list.seen.lock().expect("seen").asked[0].1, line);

    let make = fake(|root| edits(&root.join("main.rs"), json!([])), started());
    let chosen = json!({ "path": "main.rs", "line": 3, "symbol": "twice", "fix": "import:a.B" });
    make.run("fix_problem", chosen).expect("made");
    {
        let seen = make.seen.lock().expect("seen");
        assert_eq!(seen.asked[0].1, line + 4);
        assert_eq!(seen.asked[0].2, Question::Fix("import:a.B".into()));
        assert_eq!(seen.applied.len(), 1);
    }

    for found in [Value::Null, json!({ "fixes": [] })] {
        let none = fake(move |_| found.clone(), started());
        let error = none.run("fix_problem", asked.clone()).expect_err("none");
        assert_eq!(error.code(), "ai.tool-no-fix");
    }
}

#[test]
fn a_file_is_formatted_with_the_line_ends_it_has() {
    let fake = fake(|_| Value::Null, started());
    let file = fake.temp.path().join("b.rs");
    std::fs::write(&file, "a  b\r\nc\r\n").expect("write");
    let format = |path: &str| fake.run("format_file", json!({ "path": path }));
    assert_eq!(format("b.rs").expect("formatted").text, "Formatted b.rs.");
    {
        let seen = fake.written.lock().expect("written");
        let [change] = &seen[0].changes[..] else {
            panic!("{seen:?}");
        };
        let Operation::Edit { edits } = &change.operation else {
            panic!("{change:?}");
        };
        assert_eq!((edits[0].start, edits[0].old.as_deref()), (2, Some(" ")));
    }
    std::fs::write(&file, "a b\n").expect("write");
    let already = format("b.rs").expect("formatted");
    assert_eq!(already.text, "It is formatted already.");
    assert!(already.undo.is_none());
    std::fs::write(fake.temp.path().join(".gitignore"), "a\n").expect("write");
    assert_eq!(
        format(".gitignore").expect_err("none").code(),
        "ai.tool-no-formatter"
    );
}
