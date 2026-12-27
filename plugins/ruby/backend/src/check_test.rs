use super::*;
use crate::programs;

#[test]
fn what_ruby_says_is_read() {
    let path = Path::new("/work/a.rb");
    let old =
        "/work/a.rb:3: syntax error, unexpected end-of-input, expecting `end'\nputs(\n     ^\n";
    let found = findings(old, path);
    assert_eq!(found["findings"].as_array().map(Vec::len), Some(1));
    assert_eq!(found["findings"][0]["line"], 3);
    assert_eq!(
        found["findings"][0]["message"],
        "unexpected end-of-input, expecting `end'"
    );

    let new = "/work/a.rb:2: syntax errors found (SyntaxError)\n  1 | a = 1\n> 2 | b = )\n    |     ^ unexpected ')'; ignoring it\n    |    ^ expected an expression\n  3 | c\n";
    let found = findings(new, path);
    assert_eq!(
        found["findings"],
        json!([
            { "line": 2, "column": 5, "severity": "error", "message": "unexpected ')'; ignoring it", "source": "Ruby" },
            { "line": 2, "column": 4, "severity": "error", "message": "expected an expression", "source": "Ruby" },
        ])
    );
}

#[test]
fn an_installed_ruby_checks_a_file_without_running_it() {
    let Some((_, ruby)) = programs::all().into_iter().next() else {
        return;
    };
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("a b.rb");
    std::fs::write(&path, "puts 1\nx = )\n").expect("file");
    let found = check(&ruby, &path);
    assert_eq!(found["findings"][0]["line"], 2, "{found}");
    std::fs::write(&path, "raise 'run'\n").expect("file");
    assert_eq!(check(&ruby, &path), json!({ "findings": [] }));
}
