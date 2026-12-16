use std::path::Path;

use serde_json::json;

use super::{Change, Notices, notice, notice_id};
use crate::jdk::Problem;

fn no_jdk() -> Problem {
    Problem::NoJdk {
        gradle: "8.7".into(),
        min: 8,
        max: 21,
    }
}

#[test]
fn a_problem_becomes_a_notice_with_its_buttons() {
    let shown = notice(Path::new("/work/app"), &no_jdk());
    assert_eq!(shown["id"], json!("jvm:/work/app"));
    assert_eq!(shown["message"], json!("notice.no-jdk"));
    assert_eq!(
        shown["params"],
        json!({"build": "app", "gradle": "8.7", "min": 8, "max": 21})
    );
    assert_eq!(shown["actions"][0]["settings"], json!("toolchains"));
    assert_eq!(shown["actions"][1]["id"], json!("retry"));
    let named = notice(
        Path::new("/work/app"),
        &Problem::NamedMissing {
            path: "/gone".into(),
        },
    );
    assert_eq!(named["actions"].as_array().map(Vec::len), Some(1));
}

#[test]
fn notices_follow_the_windows_of_their_project() {
    let (project, build, other) = (
        Path::new("/work"),
        Path::new("/work/app"),
        Path::new("/else"),
    );
    let mut notices = Notices::default();
    assert!(notices.opened("w1", project).is_empty());
    notices.opened("w2", other);
    let changes = notices.report(project, build, Some(&no_jdk()));
    assert!(matches!(changes.as_slice(), [Change::Show { window, .. }] if window == "w1"));
    // The same problem again changes nothing; a window opening the project gets it.
    assert!(notices.report(project, build, Some(&no_jdk())).is_empty());
    assert_eq!(notices.opened("w3", project).len(), 1);
    // Closed in a window: not shown there again until the project opens there again.
    notices.dismissed("w1", &notice_id(build));
    let named = Problem::NamedMissing {
        path: "/gone".into(),
    };
    let changes = notices.report(project, build, Some(&named));
    assert!(matches!(changes.as_slice(), [Change::Show { window, .. }] if window == "w3"));
    // A button pressed: the project to import again, and the notice shown again if it stays.
    assert_eq!(notices.acted(&notice_id(build)).as_deref(), Some(project));
    assert_eq!(notices.report(project, build, Some(&named)).len(), 1);
    // Imported at last: taken away.
    let changes = notices.report(project, build, None);
    let cleared: Vec<&str> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Clear { window, id } if *id == notice_id(build) => Some(window.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(cleared, ["w1", "w3"]);
    assert!(notices.report(project, build, None).is_empty());
}
