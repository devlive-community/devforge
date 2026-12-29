use super::*;

#[test]
fn a_breakpoint_is_put_where_something_runs() {
    let text = "local a = {\n}\n-- a\nif a then\n  a = 1\nelse\n  a = 2\nend\n\nlocal function f()\n  repeat a = 3\n  until a\nend\n";
    let at = |line| code_line(Path::new("a.lua"), text, line);
    assert_eq!(
        [at(1), at(2), at(3), at(6), at(8), at(12), at(13), at(14)],
        [
            Some(1),
            Some(4),
            Some(4),
            Some(7),
            Some(10),
            Some(12),
            Some(13),
            None
        ]
    );
}

#[test]
fn what_lua_runs_first_is_kept() {
    let dir = tempfile::tempdir().expect("dir");
    let launch =
        json!({ "command": "lua", "args": [], "env": { "LUA_INIT_5_4": "x = 1" }, "cwd": "/work" });
    let answer = answer(launch, dir.path()).expect("answer");
    let env = &answer["launch"]["env"];
    assert_eq!(env["DEVFORGE_LUA_INIT"], "x = 1");
    assert_eq!(env["LUA_INIT"], env["LUA_INIT_5_4"]);
    assert_eq!(env["DEVFORGE_LUA_FOLDER"], "/work");
}
