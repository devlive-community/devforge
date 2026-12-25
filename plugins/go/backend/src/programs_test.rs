use std::fs;

use super::*;

#[test]
fn programs_are_found_where_go_puts_them() {
    let dir = tempfile::tempdir().expect("dir");
    let put = |folder: &str, name: &str| {
        let ending = if cfg!(windows) { ".exe" } else { "" };
        let path = dir.path().join(folder).join(format!("{name}{ending}"));
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(&path, "").expect("write");
        path
    };
    let on_path = put("bin", "go");
    let text = |folder: &str| Some(dir.path().join(folder).display().to_string());
    let variable = |name: &str| match name {
        "PATH" => text("bin"),
        "HOME" | "USERPROFILE" => text("home"),
        _ => None,
    };
    assert_eq!(go("", &variable).expect("go"), on_path);
    assert_eq!(tool(GOPLS, "", &variable).expect("none"), None);
    let home = put("home/go/bin", "gopls");
    assert_eq!(
        tool(GOPLS, "", &variable).expect("home"),
        Some(home.clone())
    );
    let mine = put("mine", "gopls");
    let chosen = mine.display().to_string();
    assert_eq!(tool(GOPLS, &chosen, &variable).expect("own"), Some(mine));
    let error = tool(GOPLS, "/gone", &variable).expect_err("gone");
    assert_eq!(error.code(), "go.program-not-found");

    let elsewhere = |name: &str| match name {
        "GOPATH" => text("paths"),
        other => variable(other),
    };
    assert_eq!(tool(GOPLS, "", &elsewhere).expect("none"), None);
    let other = put("paths/bin", "gopls");
    assert_eq!(tool(GOPLS, "", &elsewhere).expect("path"), Some(other));

    assert_eq!(path_with(&on_path, &variable), None);
    let path = path_with(&home, &variable).expect("path");
    let first = std::env::split_paths(&path).next().expect("first");
    assert_eq!(Some(first.as_path()), home.parent());
}
