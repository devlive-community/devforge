use super::*;

#[test]
fn what_php_says_is_told_with_its_line() {
    let said = "PHP Parse error:  syntax error, unexpected token \"}\" in /work/on line/a.php on line 3\n\
                Errors parsing /work/on line/a.php\n";
    let found = findings(said);
    assert_eq!(
        found["findings"],
        json!([{
            "line": 3, "column": 1, "severity": "error", "source": "PHP",
            "message": "syntax error, unexpected token \"}\"",
        }])
    );
    assert_eq!(
        findings("No syntax errors detected in a.php\n")["findings"],
        json!([])
    );
}

/// With the PHP of this computer, when there is one.
#[test]
fn php_says_what_is_wrong_and_ends() {
    let Ok(php) = crate::programs::php("") else {
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("a.php");
    std::fs::write(&path, "<?php\n$a = ;\n").expect("written");
    assert_eq!(check(&php, &path)["findings"][0]["line"], 2);
    std::fs::write(&path, "<?php\n$a = 1;\n").expect("written");
    assert_eq!(check(&php, &path), json!({ "findings": [] }));
    let known = crate::builtin::Builtins::default()
        .of(&php)
        .expect("what PHP brings");
    let has = |name: &str| known.decls.iter().any(|decl| decl.full == name);
    assert!(has("strlen") && has("DateTime"));
}
