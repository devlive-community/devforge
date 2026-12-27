use super::*;
use crate::programs;

#[test]
fn what_lua_says_is_read() {
    let found = findings("lua: C:\\work\\a.lua:3: unexpected symbol near ')'\n");
    assert_eq!(found["findings"][0]["line"], 3);
    assert_eq!(
        found["findings"][0]["message"],
        "unexpected symbol near ')'"
    );
    assert_eq!(findings(""), json!({ "findings": [] }));
}

#[test]
fn an_installed_lua_checks_a_file_without_running_it() {
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("a b.lua");
    for (_, lua) in programs::all() {
        std::fs::write(&path, "print(1)\nx = )\n").expect("file");
        let found = check(&lua, &path);
        assert_eq!(found["findings"][0]["line"], 2, "{found}");
        std::fs::write(&path, "error('run')\n").expect("file");
        assert_eq!(check(&lua, &path), json!({ "findings": [] }));
    }
}
