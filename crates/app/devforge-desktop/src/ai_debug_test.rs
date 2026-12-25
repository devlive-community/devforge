//! The tools themselves are tested with the debugger (`debugger_test.rs`).

use super::*;

#[test]
fn frames_of_libraries_are_counted_below_the_first() {
    let frame = |name: &str, path: Option<&str>| Frame {
        id: 1,
        name: name.into(),
        path: path.map(PathBuf::from),
        source: path.is_none().then(|| "lib".into()),
        line: 3,
        column: 1,
        hint: None,
    };
    let frames = [
        frame("thrown", None),
        frame("inner", None),
        frame("mine", Some("/p/a.js")),
        frame("runner", Some("/lib/r.js")),
        frame("start", None),
    ];
    assert_eq!(
        told_stack(Path::new("/p"), &frames),
        "\n  #0 thrown (lib:3)\n  (1 of libraries)\n  #2 mine a.js:3\n  (2 of libraries)"
    );
}
